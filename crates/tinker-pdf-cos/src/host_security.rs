//! A security handler of the host's (7.6.1): what opens a document whose
//! `/Filter` names a handler this engine does not have.
//!
//! `/Encrypt` names its security handler, and anybody may have one: a vendor's
//! asks a licence server for the key, or a smart card, or the user. What such a
//! handler does is not in the file, so the engine cannot do it; a host that can
//! gives its [`SecurityHandler`], and is asked, with the encryption dictionary as
//! a value, as such a document is opened.
//!
//! It answers in one of two ways. With the file key and the ciphers it is for,
//! and the engine does the rest as it does for its own handlers, saving an update
//! under that key among it. Or by taking every string and stream itself, one at
//! a time, where the cipher is as private as the key.
//!
//! **The dictionary was written by an untrusted document**, and what the host
//! answers is checked before it is used: a key its cipher does not take is a
//! [`HandlerFault`], and nothing is decrypted under it.

use std::sync::Arc;

use tinker_pdf_crypto::handler::CryptMethod;
use tinker_pdf_crypto::{AuthOutcome, FileKey};

use crate::decrypt::{Decryptor, EncryptParams};
use crate::doc::CosDocument;
use crate::name::{Name, NameTable};
use crate::object::{Dict, ObjRef, Object};
use crate::security::{AuthLevel, EncryptionCipher, StandardDecryptor};

/// A security handler of the host's.
///
/// ```
/// # use tinker_pdf_cos::EncryptionEntry;
/// use tinker_pdf_cos::{
///     EncryptionCipher, EncryptionDictionary, EncryptionEntryValue, HostKey, SecurityHandler,
///     Unlocked,
/// };
///
/// /// The host's end of a vendor's handler, which names its keys by number.
/// struct Vendor;
///
/// impl SecurityHandler for Vendor {
///     fn unlock(&self, dictionary: &EncryptionDictionary) -> Unlocked {
///         if dictionary.handler() != b"Vendor.Secure" {
///             return Unlocked::No;
///         }
///         let Some(EncryptionEntryValue::Int(17)) = dictionary.get(b"KeyNumber") else {
///             return Unlocked::No; // A key this host was never given.
///         };
///         Unlocked::Key(HostKey::new(vec![0x5a; 16], EncryptionCipher::Aes128))
///     }
/// }
/// # let entry = |key: &[u8], value| EncryptionEntry { key: key.to_vec(), value };
/// # let mut dictionary = EncryptionDictionary::default();
///
/// // Asked of a document that has no number for its key, and of one that has.
/// let handler = EncryptionEntryValue::Name(b"Vendor.Secure".to_vec());
/// dictionary.entries.push(entry(b"Filter", handler));
/// assert!(matches!(Vendor.unlock(&dictionary), Unlocked::No));
/// dictionary.entries.push(entry(b"KeyNumber", EncryptionEntryValue::Int(17)));
/// assert!(matches!(Vendor.unlock(&dictionary), Unlocked::Key(_)));
/// ```
pub trait SecurityHandler: Send + Sync {
    /// What this host can do for a document encrypted as `dictionary` says.
    ///
    /// Asked once, as the document is opened, and only where `/Filter` names a
    /// handler that is not one of the engine's own. [`Unlocked::No`] is always an
    /// answer, and leaves the document locked.
    fn unlock(&self, dictionary: &EncryptionDictionary) -> Unlocked;

    /// The bytes of one string or stream, decrypted: asked of a host that
    /// answered [`Unlocked::PerObject`], for each of them as its object is read,
    /// from whichever thread reads it.
    ///
    /// `None` for one it cannot decrypt, which is then read as empty.
    fn decrypt(&self, item: EncryptedItem, data: &[u8]) -> Option<Vec<u8>> {
        let _ = (item, data);
        None
    }
}

/// A pair of functions is a handler: the first unlocks and the second decrypts.
impl<U, D> SecurityHandler for (U, D)
where
    U: Fn(&EncryptionDictionary) -> Unlocked + Send + Sync,
    D: Fn(EncryptedItem, &[u8]) -> Option<Vec<u8>> + Send + Sync,
{
    fn unlock(&self, dictionary: &EncryptionDictionary) -> Unlocked {
        self.0(dictionary)
    }

    fn decrypt(&self, item: EncryptedItem, data: &[u8]) -> Option<Vec<u8>> {
        self.1(item, data)
    }
}

/// What a host answers for a document ([`SecurityHandler::unlock`]).
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     pages, AuthLevel, CosDocument, DocumentBuilder, EncryptedItem, EncryptionDictionary,
/// #     SecurityHandler, Unlocked,
/// # };
/// # /// A document whose content is XORed with a byte that only its vendor knows.
/// # fn vendors() -> Vec<u8> {
/// #     let mut builder = DocumentBuilder::new();
/// #     let content = b"0 0 100 50 re f".map(|byte| byte ^ 0x5a);
/// #     builder.add_page(200.0, 100.0, |page| page.raw(&content));
/// #     let file = builder.finish();
/// #     let at = file.windows(10).position(|bytes| bytes == b"trailer\n<<").unwrap() + 10;
/// #     let encrypt = b"/Encrypt <</Filter /Vendor.Secure/V 4/KeyNumber 17>>";
/// #     [&file[..at], encrypt, &file[at..]].concat()
/// # }
/// // A cipher that only the vendor has: what is encrypted comes here, a piece at a time.
/// let unlock = |dictionary: &EncryptionDictionary| match dictionary.handler().as_slice() {
///     b"Vendor.Secure" => Unlocked::PerObject { owner: false },
///     _ => Unlocked::No,
/// };
/// let decrypt = |_: EncryptedItem, data: &[u8]| {
///     Some(data.iter().map(|byte| byte ^ 0x5a).collect::<Vec<u8>>())
/// };
/// let handler: Arc<dyn SecurityHandler> = Arc::new((unlock, decrypt));
///
/// let document = CosDocument::open(vendors())?;
/// assert_eq!(document.unlock_with(&handler), Ok(Some(AuthLevel::User)));
/// let page = pages::at(&document, 0).ok_or("no page")?;
/// assert!(pages::content_bytes(&document, &page).starts_with(b"0 0 100 50 re f"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default)]
#[non_exhaustive]
pub enum Unlocked {
    /// Nothing: the document is not one of its own, or is not to be opened.
    #[default]
    No,
    /// The file key, and the ciphers it is for.
    Key(HostKey),
    /// The host decrypts every string and stream itself
    /// ([`SecurityHandler::decrypt`]).
    PerObject {
        /// Whether the document is opened with its owner's authority, whom its
        /// permissions do not restrict.
        owner: bool,
    },
}

/// A file key of the host's, and what it is for.
///
/// The host names the ciphers, since a vendor's dictionary need not name them
/// where ISO 32000 has them. Before AES-256 each object has a key of its own,
/// made of this one (7.6.2, Algorithm 1).
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     AuthLevel, CosDocument, DocumentBuilder, DocumentEditor, EncryptedItem, Encryption,
/// #     EncryptionCipher, EncryptionDictionary, HostKey, LegacyCipher, LegacyEncryption,
/// #     SecurityHandler, Unlocked, WriteOptions,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let encryption = Encryption {
/// #     user_password: "read".to_string(),
/// #     owner_password: String::new(),
/// #     permissions: -4,
/// #     entropy: [7; 48],
/// # };
/// # let old = Some(LegacyEncryption::new(LegacyCipher::Aes128, encryption)?);
/// # let options = WriteOptions { legacy_encryption: old, ..WriteOptions::default() };
/// # let mut file = editor.save(&options);
/// # let opened = CosDocument::open(file.clone())?;
/// # opened.authenticate("read")?;
/// # let key = opened.file_key().ok_or("no key")?.key().to_vec();
/// # let at = file.windows(9).position(|bytes| bytes == b"/Standard").ok_or("no handler")?;
/// # file[at..at + 9].copy_from_slice(b"/VendorAB");
/// // The key that a licence server gave for the document, whose owner is who asked for it.
/// let unlock = move |_: &EncryptionDictionary| {
///     let mut key = HostKey::new(key.clone(), EncryptionCipher::Aes128);
///     key.owner = true;
///     Unlocked::Key(key)
/// };
/// let handler: Arc<dyn SecurityHandler> =
///     Arc::new((unlock, |_: EncryptedItem, _: &[u8]| None::<Vec<u8>>));
/// let document = CosDocument::open(file)?;
/// assert_eq!(document.unlock_with(&handler), Ok(Some(AuthLevel::Owner)));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone)]
#[non_exhaustive]
pub struct HostKey {
    /// The key: 5 to 16 bytes for RC4, 16 for AES-128, 32 for AES-256.
    pub key: Vec<u8>,
    /// What the streams are encrypted by.
    pub streams: EncryptionCipher,
    /// What the strings are encrypted by.
    pub strings: EncryptionCipher,
    /// What the embedded files are encrypted by (7.11.4), which a document may
    /// have under a cipher of their own, or be the only ones to have one.
    pub files: EncryptionCipher,
    /// Whether the document is opened with its owner's authority, whom its
    /// permissions do not restrict.
    pub owner: bool,
}

impl HostKey {
    /// `key` for everything there is, with the user's authority.
    #[must_use]
    pub fn new(key: Vec<u8>, cipher: EncryptionCipher) -> HostKey {
        HostKey {
            key,
            streams: cipher,
            strings: cipher,
            files: cipher,
            owner: false,
        }
    }
}

impl core::fmt::Debug for HostKey {
    /// The key is not printed, only how long it is.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("HostKey")
            .field("bytes", &self.key.len())
            .field("streams", &self.streams)
            .field("strings", &self.strings)
            .field("files", &self.files)
            .field("owner", &self.owner)
            .finish_non_exhaustive()
    }
}

/// One thing a host is asked to decrypt.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     pages, CosDocument, DocumentBuilder, EncryptedItem, EncryptionDictionary,
/// #     SecurityHandler, Unlocked,
/// # };
/// # /// A document whose content is XORed with a byte that only its vendor knows.
/// # fn vendors() -> Vec<u8> {
/// #     let mut builder = DocumentBuilder::new();
/// #     let content = b"0 0 100 50 re f".map(|byte| byte ^ 0x5a);
/// #     builder.add_page(200.0, 100.0, |page| page.raw(&content));
/// #     let file = builder.finish();
/// #     let at = file.windows(10).position(|bytes| bytes == b"trailer\n<<").unwrap() + 10;
/// #     let encrypt = b"/Encrypt <</Filter /Vendor.Secure/V 4/KeyNumber 17>>";
/// #     [&file[..at], encrypt, &file[at..]].concat()
/// # }
/// let unlock = |_: &EncryptionDictionary| Unlocked::PerObject { owner: false };
/// let (asked, all) = std::sync::mpsc::channel();
/// let decrypt = move |item: EncryptedItem, data: &[u8]| {
///     asked.send(item).ok()?;
///     Some(data.iter().map(|byte| byte ^ 0x5a).collect::<Vec<u8>>())
/// };
/// let handler: Arc<dyn SecurityHandler> = Arc::new((unlock, decrypt));
/// let document = CosDocument::open(vendors())?;
/// document.unlock_with(&handler)?;
/// let page = pages::at(&document, 0).ok_or("no page")?;
/// pages::content_bytes(&document, &page);
/// // The object that is asked for, by which a vendor may have a key for each.
/// let item: EncryptedItem = all.try_recv()?;
/// assert_eq!(pages::contents(&document, &page), [item.object]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct EncryptedItem {
    /// The indirect object it is in, or is.
    pub object: ObjRef,
    /// What of that object it is.
    pub kind: EncryptedKind,
}

/// What of an object a host is asked to decrypt.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     pages, CosDocument, DocumentBuilder, EncryptedItem, EncryptedKind, EncryptionDictionary,
/// #     SecurityHandler, Unlocked,
/// # };
/// # /// A document whose content is XORed with a byte that only its vendor knows.
/// # fn vendors() -> Vec<u8> {
/// #     let mut builder = DocumentBuilder::new();
/// #     let content = b"0 0 100 50 re f".map(|byte| byte ^ 0x5a);
/// #     builder.add_page(200.0, 100.0, |page| page.raw(&content));
/// #     let file = builder.finish();
/// #     let at = file.windows(10).position(|bytes| bytes == b"trailer\n<<").unwrap() + 10;
/// #     let encrypt = b"/Encrypt <</Filter /Vendor.Secure/V 4/KeyNumber 17>>";
/// #     [&file[..at], encrypt, &file[at..]].concat()
/// # }
/// let unlock = |_: &EncryptionDictionary| Unlocked::PerObject { owner: false };
/// // The right to what is on the pages, and not to the files that are attached.
/// let decrypt = |item: EncryptedItem, data: &[u8]| match item.kind {
///     EncryptedKind::File => None,
///     _ => Some(data.iter().map(|byte| byte ^ 0x5a).collect::<Vec<u8>>()),
/// };
/// let handler: Arc<dyn SecurityHandler> = Arc::new((unlock, decrypt));
/// let document = CosDocument::open(vendors())?;
/// document.unlock_with(&handler)?;
/// let page = pages::at(&document, 0).ok_or("no page")?;
/// assert!(pages::content_bytes(&document, &page).starts_with(b"0 0 100 50 re f"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum EncryptedKind {
    /// A string somewhere in it.
    String,
    /// Its stream.
    Stream,
    /// Its stream, which is an embedded file's (7.11.4).
    File,
}

/// Why a host's answer could not be used.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     CosDocument, DocumentBuilder, EncryptedItem, EncryptionCipher, EncryptionDictionary,
/// #     HandlerFault, HostKey, SecurityHandler, Unlocked,
/// # };
/// # /// A document whose content is XORed with a byte that only its vendor knows.
/// # fn vendors() -> Vec<u8> {
/// #     let mut builder = DocumentBuilder::new();
/// #     let content = b"0 0 100 50 re f".map(|byte| byte ^ 0x5a);
/// #     builder.add_page(200.0, 100.0, |page| page.raw(&content));
/// #     let file = builder.finish();
/// #     let at = file.windows(10).position(|bytes| bytes == b"trailer\n<<").unwrap() + 10;
/// #     let encrypt = b"/Encrypt <</Filter /Vendor.Secure/V 4/KeyNumber 17>>";
/// #     [&file[..at], encrypt, &file[at..]].concat()
/// # }
/// // A key of 128 bits, said to be for a cipher that takes 256.
/// let unlock = |_: &EncryptionDictionary| {
///     Unlocked::Key(HostKey::new(vec![0x5a; 16], EncryptionCipher::Aes256))
/// };
/// let handler: Arc<dyn SecurityHandler> =
///     Arc::new((unlock, |_: EncryptedItem, _: &[u8]| None::<Vec<u8>>));
/// let document = CosDocument::open(vendors())?;
/// let fault = HandlerFault::KeyLength { cipher: EncryptionCipher::Aes256, bytes: 16 };
/// assert_eq!(document.unlock_with(&handler), Err(fault));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum HandlerFault {
    /// The key is of a length that its cipher does not take.
    ///
    /// Remedy: have the host's handler give a key as long as its cipher takes.
    KeyLength {
        /// The cipher it was given for.
        cipher: EncryptionCipher,
        /// How many bytes it has.
        bytes: usize,
    },
    /// The cipher is [`EncryptionCipher::Private`], which is no cipher a key can
    /// be given for: the host has it, and decrypts by [`Unlocked::PerObject`].
    ///
    /// Remedy: have the host's handler decrypt each object itself
    /// (`Unlocked::PerObject`).
    PrivateCipher,
}

impl core::fmt::Display for HandlerFault {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            HandlerFault::KeyLength { cipher, bytes } => {
                write!(
                    f,
                    "the host's key has {bytes} bytes, which {cipher:?} does not take"
                )
            }
            HandlerFault::PrivateCipher => {
                f.write_str("the host gave a key for a cipher only it has")
            }
        }
    }
}

impl std::error::Error for HandlerFault {}

/// The `/Encrypt` dictionary of a document, as a value of its own.
///
/// Everything in it was written by an untrusted document.
///
/// ```
/// # use tinker_pdf_cos::{EncryptionDictionary, EncryptionEntry, EncryptionEntryValue};
/// // As a host's handler is given it, made here to try the handler with.
/// let mut dictionary = EncryptionDictionary::default();
/// let entry = |key: &[u8], value| EncryptionEntry { key: key.to_vec(), value };
/// dictionary.entries = vec![
///     entry(b"Filter", EncryptionEntryValue::Name(b"Vendor.Secure".to_vec())),
///     entry(b"KeyNumber", EncryptionEntryValue::Int(17)),
/// ];
/// assert_eq!(dictionary.handler(), b"Vendor.Secure");
/// assert_eq!(dictionary.get(b"KeyNumber"), Some(EncryptionEntryValue::Int(17)));
/// assert_eq!(dictionary.get(b"V"), None);
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct EncryptionDictionary {
    /// Every entry, in the file's order. A value the dictionary refers to is an
    /// [`EncryptionEntryValue::Ref`]: what is in another object is not looked up,
    /// since whether that is encrypted is what is being asked.
    pub entries: Vec<EncryptionEntry>,
    /// The first string of the file's `/ID` (14.4), which handlers mix into
    /// their keys.
    pub identifier: Option<Vec<u8>>,
}

/// One entry of a dictionary.
///
/// ```
/// # use tinker_pdf_cos::{EncryptionDictionary, EncryptionEntry, EncryptionEntryValue};
/// # let mut dictionary = EncryptionDictionary::default();
/// # let entry = |key: &[u8], value| EncryptionEntry { key: key.to_vec(), value };
/// # let filters = vec![entry(b"VendorCF", EncryptionEntryValue::Dict(vec![]))];
/// # dictionary.entries = vec![entry(b"CF", EncryptionEntryValue::Dict(filters))];
/// // The names of the crypt filters, each an entry of the dictionary that `/CF` is.
/// let filters: Vec<EncryptionEntry> = match dictionary.get(b"CF") {
///     Some(EncryptionEntryValue::Dict(filters)) => filters,
///     _ => Vec::new(),
/// };
/// assert_eq!(filters.len(), 1);
/// assert_eq!(filters[0].key, b"VendorCF");
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct EncryptionEntry {
    /// The key, without its `/`.
    pub key: Vec<u8>,
    /// What it says.
    pub value: EncryptionEntryValue,
}

/// A value in an encryption dictionary (7.3).
///
/// ```
/// # use tinker_pdf_cos::EncryptionEntryValue;
/// /// A number that some files have as an integer and some as a string.
/// fn number(value: &EncryptionEntryValue) -> Option<i64> {
///     match value {
///         EncryptionEntryValue::Int(number) => Some(*number),
///         EncryptionEntryValue::String(digits) => std::str::from_utf8(digits).ok()?.parse().ok(),
///         _ => None,
///     }
/// }
/// assert_eq!(number(&EncryptionEntryValue::Int(17)), Some(17));
/// assert_eq!(number(&EncryptionEntryValue::String(b"17".to_vec())), Some(17));
/// assert_eq!(number(&EncryptionEntryValue::Null), None);
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum EncryptionEntryValue {
    /// `null`.
    Null,
    /// `true` or `false`.
    Bool(bool),
    /// An integer.
    Int(i64),
    /// A real number.
    Real(f64),
    /// A string's bytes, which are never encrypted here (7.6.2).
    String(Vec<u8>),
    /// A name, without its `/`.
    Name(Vec<u8>),
    /// An array.
    Array(Vec<EncryptionEntryValue>),
    /// A dictionary, in the file's order.
    Dict(Vec<EncryptionEntry>),
    /// A reference to another object.
    Ref(ObjRef),
}

impl EncryptionDictionary {
    /// What `key` says, the first time it is there.
    #[must_use]
    pub fn get(&self, key: &[u8]) -> Option<EncryptionEntryValue> {
        let entry = self.entries.iter().find(|entry| entry.key == key)?;
        Some(entry.value.clone())
    }

    /// `/Filter`, the handler's name. Empty where it is none.
    #[must_use]
    pub fn handler(&self) -> Vec<u8> {
        match self.get(b"Filter") {
            Some(EncryptionEntryValue::Name(name) | EncryptionEntryValue::String(name)) => name,
            _ => Vec::new(),
        }
    }

    /// `dict` as a value.
    fn of(dict: &Dict, identifier: Option<Vec<u8>>, names: &NameTable) -> EncryptionDictionary {
        EncryptionDictionary {
            entries: entries_of(dict, names, 0),
            identifier,
        }
    }
}

fn entries_of(dict: &Dict, names: &NameTable, depth: u32) -> Vec<EncryptionEntry> {
    dict.iter()
        .map(|(key, value)| EncryptionEntry {
            key: spelled(*key, names),
            value: value_of(value, names, depth),
        })
        .collect()
}

fn spelled(name: Name, names: &NameTable) -> Vec<u8> {
    names.bytes(name).map(|b| b.to_vec()).unwrap_or_default()
}

/// The parser bounded how deep a value goes, by the same number.
fn value_of(object: &Object, names: &NameTable, depth: u32) -> EncryptionEntryValue {
    if depth > crate::limits::MAX_NEST_DEPTH {
        return EncryptionEntryValue::Null;
    }
    match object {
        // A stream is an object of its own, and never in a dictionary.
        Object::Null | Object::Stream(_) => EncryptionEntryValue::Null,
        Object::Bool(value) => EncryptionEntryValue::Bool(*value),
        Object::Int(value) => EncryptionEntryValue::Int(*value),
        Object::Real(value) => EncryptionEntryValue::Real(*value),
        Object::String(string) => EncryptionEntryValue::String(string.bytes.clone()),
        Object::Name(name) => EncryptionEntryValue::Name(spelled(*name, names)),
        Object::Array(items) => {
            let items = items.iter().map(|item| value_of(item, names, depth + 1));
            EncryptionEntryValue::Array(items.collect())
        }
        Object::Dict(dict) => EncryptionEntryValue::Dict(entries_of(dict, names, depth + 1)),
        Object::Ref(to) => EncryptionEntryValue::Ref(*to),
    }
}

/// Every string and stream, asked of the host.
struct HostDecryptor {
    handler: Arc<dyn SecurityHandler>,
}

impl HostDecryptor {
    fn ask(&self, object: ObjRef, kind: EncryptedKind, data: &[u8]) -> Vec<u8> {
        let item = EncryptedItem { object, kind };
        self.handler.decrypt(item, data).unwrap_or_default()
    }
}

impl Decryptor for HostDecryptor {
    fn decrypt_string(&self, containing: ObjRef, data: &[u8]) -> Vec<u8> {
        self.ask(containing, EncryptedKind::String, data)
    }

    fn decrypt_stream(&self, r: ObjRef, data: &[u8]) -> Vec<u8> {
        self.ask(r, EncryptedKind::Stream, data)
    }

    fn decrypt_file(&self, r: ObjRef, data: &[u8]) -> Vec<u8> {
        self.ask(r, EncryptedKind::File, data)
    }
}

/// How a cipher is keyed, where `key` is one it takes.
fn method(cipher: EncryptionCipher, key: &[u8]) -> Result<CryptMethod, HandlerFault> {
    let (method, is_taken) = match cipher {
        EncryptionCipher::None => (CryptMethod::Identity, true),
        EncryptionCipher::Rc4 => (CryptMethod::Rc4, (5..=16).contains(&key.len())),
        EncryptionCipher::Aes128 => (CryptMethod::AesV2, key.len() == 16),
        EncryptionCipher::Aes256 => (CryptMethod::AesV3, key.len() == 32),
        EncryptionCipher::Private => return Err(HandlerFault::PrivateCipher),
    };
    if is_taken {
        Ok(method)
    } else {
        Err(HandlerFault::KeyLength {
            cipher,
            bytes: key.len(),
        })
    }
}

/// Whether the engine has the handler `/Filter` names, so that no host is asked.
pub(crate) fn is_own(params: &EncryptParams) -> bool {
    matches!(
        params.filter.as_deref(),
        None | Some(b"Standard" | b"Adobe.PubSec")
    )
}

/// What a host's answer comes to.
pub(crate) struct HostSecurity {
    pub(crate) decryptor: Arc<dyn Decryptor>,
    /// The file key, where the host gave it.
    pub(crate) key: Option<FileKey>,
    pub(crate) level: AuthLevel,
}

/// What `handler` does for `document`, whose `/Encrypt` is `params`, or `None`
/// where it does nothing for it.
pub(crate) fn unlock(
    document: &CosDocument,
    params: &EncryptParams,
    handler: &Arc<dyn SecurityHandler>,
) -> Result<Option<HostSecurity>, HandlerFault> {
    let encrypt = document.resolve_key(document.trailer(), Name::ENCRYPT);
    let Some(dict) = encrypt.as_dict() else {
        return Ok(None);
    };
    let identifier = params.id_first.clone();
    let dictionary = EncryptionDictionary::of(dict, identifier, &document.name_table());
    let level = |owner: bool| {
        if owner {
            AuthLevel::Owner
        } else {
            AuthLevel::User
        }
    };
    Ok(match handler.unlock(&dictionary) {
        Unlocked::No => None,
        Unlocked::PerObject { owner } => Some(HostSecurity {
            decryptor: Arc::new(HostDecryptor {
                handler: Arc::clone(handler),
            }),
            key: None,
            level: level(owner),
        }),
        Unlocked::Key(host) => {
            let streams = method(host.streams, &host.key)?;
            let strings = method(host.strings, &host.key)?;
            let files = method(host.files, &host.key)?;
            let outcome = if host.owner {
                AuthOutcome::Owner
            } else {
                AuthOutcome::User
            };
            // The revision says whether an object has a key of its own.
            let revision = if host.key.len() == 32 { 6 } else { 4 };
            let mut key = FileKey::from_derived(host.key, revision, streams, strings, outcome);
            if files != streams {
                key = key.with_files(files, None);
            }
            Some(HostSecurity {
                decryptor: Arc::new(StandardDecryptor::from_key(key.clone())),
                key: Some(key),
                level: level(host.owner),
            })
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a key is for is checked before it is one.
    #[test]
    fn a_key_its_cipher_does_not_take_is_named() {
        use EncryptionCipher::{Aes128, Aes256, None as Clear, Private, Rc4};
        for bytes in 0..=40 {
            let key = vec![0; bytes];
            for (cipher, is_taken) in [
                (Clear, true),
                (Rc4, (5..=16).contains(&bytes)),
                (Aes128, bytes == 16),
                (Aes256, bytes == 32),
            ] {
                let fault = HandlerFault::KeyLength { cipher, bytes };
                assert_eq!(method(cipher, &key).err(), (!is_taken).then_some(fault));
            }
        }
        assert_eq!(method(Private, &[0; 16]), Err(HandlerFault::PrivateCipher));
    }

    /// A key is in no line that is printed, whoever gave it.
    #[test]
    fn a_hosts_key_is_not_printed() {
        let key = HostKey::new(vec![0xab; 16], EncryptionCipher::Aes128);
        let printed = format!("{:?}", Unlocked::Key(key));
        assert!(printed.contains("bytes: 16"), "{printed}");
        assert!(!printed.contains("171"), "{printed}");
    }
}
