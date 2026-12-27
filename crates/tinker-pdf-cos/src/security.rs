//! Wiring the standard security handler to the document (7.6).
//!
//! [`crate::decrypt`] owns the call sites and their exemptions; this module
//! owns the translation between `/Encrypt`'s vocabulary and the plain values
//! `tinker-pdf-crypto` consumes, and the decryptor that results.

use std::sync::Arc;

use tinker_pdf_crypto::handler::{self, CryptMethod, FileKey, HandlerParams};
use tinker_pdf_crypto::{AuthOutcome, Permissions};

use tinker_pdf_font::encoding::{base_char, BaseEncoding};

use crate::decrypt::{CryptFilterParams, Decryptor, EncryptParams};
use crate::object::ObjRef;
use crate::pubsec;
use crate::text_string::pdf_doc_code;

/// How far a password got.
///
/// Distinguishing the two levels is the point: a document opened with the
/// owner password is unrestricted, and an engine that only knows "a password
/// worked" cannot say so. Ordered, so `>=` expresses "at least this much
/// authority".
///
/// ```
/// # use tinker_pdf_cos::{AuthLevel, CosDocument};
/// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/permissions-noprint.pdf");
/// # let file = std::fs::read(file)?;
/// for (password, may_print) in [("user", false), ("owner", true)] {
///     let document = CosDocument::open(file.clone())?;
///     let level = document.authenticate(password)?;
///     assert_eq!(level >= AuthLevel::Owner, may_print);
///     assert_eq!(document.permissions().print(), may_print);
/// }
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum AuthLevel {
    /// The document is not encrypted, or no password has been accepted.
    #[default]
    None,
    /// The user password matched; the document's permissions apply.
    User,
    /// The owner password matched; restrictions are lifted.
    Owner,
}

/// Why authentication did not succeed.
///
/// ```
/// # use tinker_pdf_cos::{AuthError, AuthLevel, CosDocument};
/// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/encrypted-aes256.pdf");
/// # let document = CosDocument::open(std::fs::read(file)?)?;
/// // Somebody is asked again for as long as another password could be the right one.
/// let mut typed = ["sesame", "open-sesame"].into_iter();
/// let level = loop {
///     let password = typed.next().ok_or("nobody knows it")?;
///     match document.authenticate(password) {
///         Err(AuthError::WrongPassword) => continue,
///         answer => break answer?,
///     }
/// };
/// assert_eq!(level, AuthLevel::User);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthError {
    /// The document is not encrypted, so there is nothing to authenticate.
    ///
    /// Remedy: none is needed: the document is open.
    NotEncrypted,
    /// `/Filter` names a handler this engine does not implement — a vendor's
    /// own, for which no host's handler answered as the document was opened
    /// ([`crate::SecurityHandler`]), or `/Adobe.PubSec` reached through the
    /// *password* door.
    ///
    /// The public-key handler is implemented ([`crate::pubsec`]) and needs a
    /// key rather than a password, so a caller that offered a password to one
    /// gets this and not `WrongPassword`: no password was ever going to work,
    /// and saying "wrong password" would send them looking for a better one.
    ///
    /// Remedy: hand in a handler that knows it with
    /// `OpenOptions::with_security_handler`, or open it by a recipient's key
    /// with `Document::authenticate_with_recipient`.
    UnsupportedHandler,
    /// Neither the user nor the owner password matched.
    ///
    /// Remedy: give the password again. Its capitals count, and either of the
    /// two will do.
    WrongPassword,
}

impl std::fmt::Display for AuthError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            AuthError::NotEncrypted => "the document is not encrypted",
            AuthError::UnsupportedHandler => {
                "the document's security handler is not one this engine implements"
            }
            AuthError::WrongPassword => "neither the user nor the owner password matched",
        })
    }
}

impl std::error::Error for AuthError {}

/// How a password's characters were spelled when it opened a document.
///
/// Revisions 5 and 6 take a password as UTF-8 and nothing else. Before them it
/// is a string of bytes (ISO 32000-1 7.6.3.3, Algorithm 2), and which bytes a
/// character is was the business of whatever wrote the file: a program that went
/// by PDF's own encoding of text used PDFDocEncoding, and one that passed on
/// what its platform gave it used the platform's. A password of ASCII alone is
/// the same bytes in all of these, and is tried once.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     CosDocument, DocumentBuilder, DocumentEditor, Encryption, LegacyCipher,
/// #     LegacyEncryption, OpenedBy, PasswordEncoding, WriteOptions,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let encryption = Encryption {
/// #     user_password: "stra\u{df}e".to_string(),
/// #     owner_password: "own".to_string(),
/// #     permissions: -4,
/// #     entropy: [7; 48],
/// # };
/// # let old = Some(LegacyEncryption::new(LegacyCipher::Aes128, encryption)?);
/// # let file = editor.save(&WriteOptions { legacy_encryption: old, ..WriteOptions::default() });
/// // An old file, whose writer made bytes of the password by PDF's own encoding of text.
/// let document = CosDocument::open(file)?;
/// document.authenticate("stra\u{df}e")?;
/// let opened_by = document.encryption().and_then(|report| report.opened_by);
/// assert_eq!(opened_by, Some(OpenedBy::UserPassword(PasswordEncoding::PdfDoc)));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PasswordEncoding {
    /// UTF-8, which is the password as it was given.
    Utf8,
    /// PDFDocEncoding (ISO 32000-1 Annex D.3).
    PdfDoc,
    /// WinAnsiEncoding (Annex D.2), which is Windows code page 1252.
    WinAnsi,
    /// MacRomanEncoding (Annex D.2).
    MacRoman,
}

impl PasswordEncoding {
    /// Every one, in the order they are tried in. First the password as it was
    /// given, so that one which opens a document that way costs what it costs
    /// alone; then PDF's own encoding of text (7.9.2.2), and then the two a
    /// platform would have used.
    const TRIED: [PasswordEncoding; 4] = [
        PasswordEncoding::Utf8,
        PasswordEncoding::PdfDoc,
        PasswordEncoding::WinAnsi,
        PasswordEncoding::MacRoman,
    ];

    /// `password` in this encoding, or `None` where it has no code for one of
    /// the characters.
    fn spell(self, password: &str) -> Option<Vec<u8>> {
        let by = |encoding: BaseEncoding| {
            let code = |c: char| (0x20..=0xff).find(|&code| base_char(encoding, code) == Some(c));
            password.chars().map(code).collect()
        };
        match self {
            PasswordEncoding::Utf8 => Some(password.as_bytes().to_vec()),
            PasswordEncoding::PdfDoc => password.chars().map(pdf_doc_code).collect(),
            PasswordEncoding::WinAnsi => by(BaseEncoding::WinAnsi),
            PasswordEncoding::MacRoman => by(BaseEncoding::MacRoman),
        }
    }
}

/// The byte strings `password` is tried as at `revision`, in order, and the
/// encoding each is in: at most [`PasswordEncoding::TRIED`]'s four, and one
/// where the revision or the password leaves no choice. Each is spelled when it
/// is asked for, so a password that opens the document as it was given is spelled
/// in no other way.
fn spellings(
    password: &str,
    revision: i64,
) -> impl Iterator<Item = (PasswordEncoding, Vec<u8>)> + '_ {
    let is_settled = revision >= 5 || password.is_ascii();
    let encodings = if is_settled {
        1
    } else {
        PasswordEncoding::TRIED.len()
    };
    let mut tried: Vec<Vec<u8>> = Vec::new();
    let encodings = PasswordEncoding::TRIED.into_iter().take(encodings);
    encodings.filter_map(move |encoding| {
        let mut bytes = encoding.spell(password)?;
        if !is_settled {
            // Algorithm 2 step (a) reads no more of it.
            bytes.truncate(32);
        }
        if tried.contains(&bytes) {
            return None;
        }
        tried.push(bytes.clone());
        Some((encoding, bytes))
    })
}

/// What opened an encrypted document. It says how and never with what: neither
/// a password nor a key is in it.
///
/// ```
/// # use tinker_pdf_cos::{CosDocument, OpenedBy};
/// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/encrypted-aes256.pdf");
/// # let document = CosDocument::open(std::fs::read(file)?)?;
/// document.authenticate("owner-secret")?;
/// let report = document.encryption().ok_or("not encrypted")?;
/// let line = match report.opened_by {
///     Some(OpenedBy::OwnerPassword(_)) => "opened by its owner",
///     Some(OpenedBy::UserPassword(_)) => "opened by a reader",
///     Some(_) => "opened with a key",
///     None => "locked",
/// };
/// assert_eq!(line, "opened by its owner");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum OpenedBy {
    /// The user password, spelled so.
    UserPassword(PasswordEncoding),
    /// The owner password, spelled so.
    OwnerPassword(PasswordEncoding),
    /// A recipient's private key (7.6.5).
    Recipient,
    /// The file key itself.
    FileKey,
    /// The host's own security handler ([`crate::SecurityHandler`]).
    SecurityHandler,
}

/// The cipher a crypt filter puts a document's bytes through (7.6.5, Table 25).
///
/// ```
/// # use tinker_pdf_cos::{CosDocument, EncryptionCipher};
/// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/encrypted-aes256.pdf");
/// # let document = CosDocument::open(std::fs::read(file)?)?;
/// // Whether anything in a document is encrypted by less than AES.
/// let report = document.encryption().ok_or("not encrypted")?;
/// let is_weak = |cipher| matches!(cipher, EncryptionCipher::None | EncryptionCipher::Rc4);
/// let ciphers = [report.streams, report.strings, report.files];
/// assert!(!ciphers.into_iter().any(is_weak));
/// assert_eq!(report.streams, EncryptionCipher::Aes256);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum EncryptionCipher {
    /// None: `/Identity`, or a filter whose `/CFM` is `/None` or is not one
    /// this engine has. The bytes are read as they are stored.
    None,
    /// RC4, with a key of its own for each object.
    Rc4,
    /// AES-128 in CBC mode, with a key of its own for each object (`/AESV2`).
    Aes128,
    /// AES-256 in CBC mode, with the file key (`/AESV3`).
    Aes256,
    /// One that only the host's security handler has, which decrypts every
    /// string and stream itself ([`crate::Unlocked::PerObject`]).
    Private,
}

impl From<CryptMethod> for EncryptionCipher {
    fn from(method: CryptMethod) -> Self {
        match method {
            CryptMethod::Identity => EncryptionCipher::None,
            CryptMethod::Rc4 => EncryptionCipher::Rc4,
            CryptMethod::AesV2 => EncryptionCipher::Aes128,
            CryptMethod::AesV3 => EncryptionCipher::Aes256,
        }
    }
}

/// How a document is encrypted, and what opened it
/// ([`crate::CosDocument::encryption`]).
///
/// It holds no password and no key, so it can be printed, logged and sent on.
///
/// ```
/// # use tinker_pdf_cos::{CosDocument, EncryptionReport};
/// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/permissions-noprint.pdf");
/// # let document = CosDocument::open(std::fs::read(file)?)?;
/// let report: EncryptionReport = document.encryption().ok_or("not encrypted")?;
/// assert_eq!((report.handler.as_str(), report.key_bits), ("Standard", 256));
/// assert_eq!(report.opened_by, None);
/// // What the file allows whoever is not its owner, whether or not it is open.
/// assert!(report.permissions.copy() && !report.permissions.print());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct EncryptionReport {
    /// `/Filter`, the security handler's name: `Standard`, `Adobe.PubSec`, or
    /// a vendor's own. Empty where the file has none.
    pub handler: String,
    /// `/SubFilter`.
    pub sub_filter: Option<String>,
    /// `/V`, which algorithms are in use (Table 20). 0 where it is absent.
    pub version: i64,
    /// `/R`, the standard handler's revision (Table 21), or the one `/V`
    /// implies where the file has none. `None` for another handler without one.
    pub revision: Option<i64>,
    /// How many bits the file key has. 0 where only the host's handler has it.
    pub key_bits: usize,
    /// What the streams are encrypted by.
    pub streams: EncryptionCipher,
    /// What the strings are encrypted by.
    pub strings: EncryptionCipher,
    /// What the embedded files are encrypted by: what the streams are, unless
    /// the document has a crypt filter for them (`/EFF`).
    pub files: EncryptionCipher,
    /// Whether the document's metadata stream is encrypted with the others
    /// (`/EncryptMetadata`).
    pub metadata: bool,
    /// `/P` as the file states it, whoever has opened it:
    /// [`crate::CosDocument::permissions`] is what applies to them.
    pub permissions: Permissions,
    /// What opened the document, or `None` while nothing has.
    pub opened_by: Option<OpenedBy>,
}

/// Why a document was not opened with a file key.
///
/// ```
/// # use tinker_pdf_cos::{CosDocument, FileKeyError};
/// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/encrypted-aes256.pdf");
/// # let document = CosDocument::open(std::fs::read(file)?)?;
/// let short = document.authenticate_with_file_key(&[0; 16]);
/// assert_eq!(short, Err(FileKeyError::WrongLength { expected: 32, found: 16 }));
/// let another = document.authenticate_with_file_key(&[0; 32]);
/// assert_eq!(another, Err(FileKeyError::WrongKey));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum FileKeyError {
    /// The document is not encrypted, so there is nothing to open.
    ///
    /// Remedy: none is needed: the document is open.
    NotEncrypted,
    /// `/V` names no algorithm that ISO 32000 describes, so there is no saying
    /// what the key is for.
    ///
    /// Remedy: open the document with the program that encrypted it.
    UnsupportedAlgorithm {
        /// `/V`.
        version: i64,
    },
    /// The key is not as long as the document's.
    ///
    /// Remedy: give the key as `Document::file_key` gave it, whole.
    WrongLength {
        /// How many bytes the document's file key has.
        expected: usize,
        /// How many this one has.
        found: usize,
    },
    /// It is not the document's file key: `/U`, or from revision 5 on
    /// `/Perms`, does not decrypt under it to what every document has there.
    ///
    /// Remedy: give the key of this document, which every document has another
    /// of, or its password.
    WrongKey,
}

impl std::fmt::Display for FileKeyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FileKeyError::NotEncrypted => f.write_str("the document is not encrypted"),
            FileKeyError::UnsupportedAlgorithm { version } => {
                write!(f, "/V {version} names no algorithm this engine has")
            }
            FileKeyError::WrongLength { expected, found } => {
                write!(f, "the file key has {expected} bytes, not {found}")
            }
            FileKeyError::WrongKey => f.write_str("the key is not the document's file key"),
        }
    }
}

impl std::error::Error for FileKeyError {}

/// The decryptor built from an authenticated [`FileKey`].
pub struct StandardDecryptor {
    key: FileKey,
}

impl StandardDecryptor {
    /// Wraps a key some handler derived.
    ///
    /// The public-key handler (7.6.5) reaches the same ciphers by a different
    /// route to the key, and there is one implementation of everything after
    /// the key on purpose — see [`tinker_pdf_crypto::handler::FileKey::from_derived`].
    pub(crate) fn from_key(key: FileKey) -> StandardDecryptor {
        StandardDecryptor { key }
    }

    /// How far the password that produced this decryptor got.
    #[must_use]
    pub fn auth_level(&self) -> AuthLevel {
        match self.key.outcome() {
            AuthOutcome::Owner => AuthLevel::Owner,
            AuthOutcome::User => AuthLevel::User,
            AuthOutcome::Failed => AuthLevel::None,
        }
    }
}

impl Decryptor for StandardDecryptor {
    fn decrypt_string(&self, containing: ObjRef, data: &[u8]) -> Vec<u8> {
        self.key
            .decrypt_string(containing.num, containing.gen, data)
    }

    fn decrypt_stream(&self, r: ObjRef, data: &[u8]) -> Vec<u8> {
        self.key.decrypt_stream(r.num, r.gen, data)
    }

    fn decrypt_file(&self, r: ObjRef, data: &[u8]) -> Vec<u8> {
        self.key.files().decrypt_stream(r.num, r.gen, data)
    }
}

/// Resolves `/StmF` or `/StrF` through `/CF` into a concrete method (7.6.5).
pub(crate) fn method_for(params: &EncryptParams, filter_name: Option<&[u8]>) -> CryptMethod {
    // 7.6.5 Table 24: both default to /Identity, and /Identity is never
    // looked up in /CF.
    let Some(name) = filter_name else {
        return CryptMethod::Identity;
    };
    if name == b"Identity" {
        return CryptMethod::Identity;
    }

    let filter = params.crypt_filters.iter().find(|f| f.name == name);
    filter.map_or(CryptMethod::Identity, method_of)
}

/// The cipher a crypt filter names by its `/CFM` (Table 25).
fn method_of(filter: &CryptFilterParams) -> CryptMethod {
    match filter.cfm.as_deref() {
        Some(b"V2") => CryptMethod::Rc4,
        Some(b"AESV2") => CryptMethod::AesV2,
        Some(b"AESV3") => CryptMethod::AesV3,
        // /None, absent, or a name from a future revision.
        _ => CryptMethod::Identity,
    }
}

/// The crypt filter that embedded files are under, where `/EFF` names another
/// than `/StmF` does (7.6.5, Table 20): its cipher, and the recipients it has
/// of its own. `None` where they are under the one every stream is: before
/// `/V 4`, without an `/EFF`, and where that names nothing `/CF` has.
pub(crate) fn files_filter(params: &EncryptParams) -> Option<(CryptMethod, &[Vec<u8>])> {
    let name = params.eff.as_deref()?;
    let of_streams = params.stm_f.as_deref().unwrap_or(b"Identity");
    if params.v.unwrap_or(0) < 4 || name == of_streams {
        return None;
    }
    if name == b"Identity" {
        return Some((CryptMethod::Identity, &[]));
    }
    let filter = params.crypt_filters.iter().find(|f| f.name == name)?;
    Some((method_of(filter), &filter.recipients))
}

/// Whether the streams of a document that `params` encrypt are encrypted, its object
/// streams among them.
pub(crate) fn encrypts_streams(params: &EncryptParams) -> bool {
    to_handler_params(params).stream_method != CryptMethod::Identity
}

/// Whether the strings of a document that `params` encrypt say nothing to whoever has no
/// key to it.
pub(crate) fn shuts_strings(params: &EncryptParams) -> bool {
    is_under_a_cipher(params, params.str_f.as_deref())
}

/// The same of its streams, but for the embedded files and those that name a crypt filter
/// of their own.
pub(crate) fn shuts_streams(params: &EncryptParams) -> bool {
    is_under_a_cipher(params, params.stm_f.as_deref())
}

/// Whether what the crypt filter `name` is for is encrypted: everything before `/V 4`, and
/// from there on what is under any that is not `/Identity`, which passes it through and is
/// the one that is meant where none is named (7.6.5, Table 20).
///
/// A filter whose cipher is the handler's own (`/CFM /None`), or that `/CF` does not have,
/// encrypts too, for all that nothing here can decrypt it.
fn is_under_a_cipher(params: &EncryptParams, name: Option<&[u8]>) -> bool {
    params.v.unwrap_or(0) < 4 || !matches!(name, None | Some(b"Identity"))
}

/// Flattens `/Encrypt` into the handler's inputs.
fn to_handler_params(params: &EncryptParams) -> HandlerParams {
    let v = params.v.unwrap_or(0);
    let r = params.r.unwrap_or(0);

    // 7.6.5: crypt filters exist only from /V 4. Before that, everything is
    // RC4 with the file key.
    let (stream_method, string_method) = if v >= 4 {
        (
            method_for(params, params.stm_f.as_deref()),
            method_for(params, params.str_f.as_deref()),
        )
    } else {
        (CryptMethod::Rc4, CryptMethod::Rc4)
    };

    HandlerParams {
        v,
        r,
        length_bits: params.length.unwrap_or(0),
        o: params.o.clone().unwrap_or_default(),
        u: params.u.clone().unwrap_or_default(),
        oe: params.oe.clone().unwrap_or_default(),
        ue: params.ue.clone().unwrap_or_default(),
        perms: params.perms.clone().unwrap_or_default(),
        // /P is a 32-bit signed value the file may store as any integer.
        p: params.p.unwrap_or(-1) as i32,
        id_first: params.id_first.clone().unwrap_or_default(),
        encrypt_metadata: params.encrypt_metadata,
        stream_method,
        string_method,
    }
}

/// A successful authentication: what to install, how far it got, and what the
/// handler tolerated on the way.
pub struct Authenticated {
    /// The decryptor to install on the document.
    pub decryptor: Arc<dyn Decryptor>,
    /// The file key itself, kept so the writer can reproduce this document's
    /// encryption when it appends to it.
    ///
    /// Reading needs only the `Decryptor` trait, and for eleven revisions that
    /// is all this carried. An incremental update is the one operation that
    /// has to *encrypt* — it appends into a file whose `/Encrypt` still
    /// stands — and it cannot ask a trait object for the key it was built
    /// from.
    pub key: FileKey,
    /// Which password matched.
    pub level: AuthLevel,
    /// What it was that opened the document.
    pub opened_by: OpenedBy,
    /// Leniency the handler applied, for the document's warning list.
    pub notes: Vec<handler::HandlerNote>,
}

/// Attempts `password` and, on success, returns the decryptor to install.
///
/// The owner password is tried first, so a document whose passwords are equal
/// authenticates at the higher level.
///
/// Before revision 5 a password that is not ASCII is tried in each of
/// [`PasswordEncoding`]'s spellings, the one it was given in first: at most
/// four, and fewer where a spelling has no code for a character or comes to
/// the bytes of an earlier one.
pub fn authenticate(params: &EncryptParams, password: &str) -> Result<Authenticated, AuthError> {
    if !is_standard(params) {
        return Err(AuthError::UnsupportedHandler);
    }

    let hp = to_handler_params(params);
    let (encoding, key) = spellings(password, hp.revision())
        .find_map(|(encoding, bytes)| Some((encoding, handler::authenticate(&hp, &bytes)?)))
        .ok_or(AuthError::WrongPassword)?;
    let key = match files_filter(params) {
        Some((method, _)) => key.with_files(method, None),
        None => key,
    };

    let notes = key.notes().to_vec();
    let decryptor = StandardDecryptor { key: key.clone() };
    let level = decryptor.auth_level();
    Ok(Authenticated {
        decryptor: Arc::new(decryptor),
        key,
        level,
        opened_by: match level {
            AuthLevel::Owner => OpenedBy::OwnerPassword(encoding),
            _ => OpenedBy::UserPassword(encoding),
        },
        notes,
    })
}

/// Opens the document with its file key, whichever handler would have found it.
///
/// Whoever holds the file key can read everything, and it says nothing of who
/// they are: so this is [`AuthLevel::User`], and the document's permissions
/// apply.
///
/// # Errors
/// [`FileKeyError`]. A standard document knows its own key, and one of another
/// handler has nothing to know it by: there a wrong key of the right length
/// opens it to noise.
pub fn authenticate_with_file_key(
    params: &EncryptParams,
    key: &[u8],
) -> Result<Authenticated, FileKeyError> {
    let hp = to_handler_params(params);
    if hp.v == 3 || hp.v > 5 {
        return Err(FileKeyError::UnsupportedAlgorithm { version: hp.v });
    }
    let expected = file_key_bytes(params, &hp);
    if key.len() != expected {
        return Err(FileKeyError::WrongLength {
            expected,
            found: key.len(),
        });
    }
    if is_standard(params) && hp.is_file_key(key) == Some(false) {
        return Err(FileKeyError::WrongKey);
    }
    let revision = if is_standard(params) {
        hp.revision()
    } else {
        // Every other handler's file key is used as the public-key one's is
        // (`crate::pubsec`): with a key for each object until /V 5.
        params.r.unwrap_or(if hp.v >= 5 { 6 } else { 4 })
    };
    let key = FileKey::from_derived(
        key.to_vec(),
        revision,
        hp.stream_method,
        hp.string_method,
        AuthOutcome::User,
    );
    let mut notes = Vec::new();
    let key = match files_filter(params) {
        None => key,
        // The key of other recipients is another (7.6.4.3), which this one says
        // nothing of.
        Some((_, own)) if !own.is_empty() && own != pubsec::envelopes(params) => {
            notes.push(handler::HandlerNote::FilesNotOpened);
            key.with_files(CryptMethod::Identity, None)
        }
        Some((method, _)) => key.with_files(method, None),
    };
    Ok(Authenticated {
        decryptor: Arc::new(StandardDecryptor::from_key(key.clone())),
        key,
        level: AuthLevel::User,
        opened_by: OpenedBy::FileKey,
        notes,
    })
}

/// Whether the standard handler is whose the document is. An absent `/Filter`
/// is a malformed file, and that handler the only plausible reading of it.
fn is_standard(params: &EncryptParams) -> bool {
    matches!(params.filter.as_deref(), None | Some(b"Standard"))
}

/// How many bytes the document's file key has. A handler that is none of the two
/// here makes its key by a rule of its own, and it is as long as the cipher takes
/// it.
fn file_key_bytes(params: &EncryptParams, hp: &HandlerParams) -> usize {
    if is_standard(params) {
        return hp.key_bytes();
    }
    let is_aes_128 = [hp.stream_method, hp.string_method].contains(&CryptMethod::AesV2);
    match params.filter.as_deref() {
        _ if hp.v >= 5 => 32,
        Some(b"Adobe.PubSec") => pubsec::length_bits(params) / 8,
        _ if is_aes_128 => 16,
        _ => hp.key_bytes(),
    }
}

/// What `params` say of a document, with what opened it and the file key that
/// is installed. Where a host's handler opened it, the ciphers are the ones the
/// host named, whatever the dictionary says of any.
pub(crate) fn report(
    params: &EncryptParams,
    opened_by: Option<OpenedBy>,
    key: Option<&FileKey>,
) -> EncryptionReport {
    let hp = to_handler_params(params);
    let files = files_filter(params).map_or(hp.stream_method, |(method, _)| method);
    let (key_bytes, [streams, strings, files]) = match (opened_by, key) {
        (Some(OpenedBy::SecurityHandler), Some(key)) => {
            let files = key.files().stream_method();
            let methods = [key.stream_method(), key.string_method(), files];
            (key.key().len(), methods.map(EncryptionCipher::from))
        }
        (Some(OpenedBy::SecurityHandler), None) => (0, [EncryptionCipher::Private; 3]),
        _ => {
            let methods = [hp.stream_method, hp.string_method, files];
            (
                file_key_bytes(params, &hp),
                methods.map(EncryptionCipher::from),
            )
        }
    };
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    EncryptionReport {
        handler: params.filter.as_deref().map(text).unwrap_or_default(),
        sub_filter: params.sub_filter.as_deref().map(text),
        version: hp.v,
        revision: if is_standard(params) {
            Some(hp.revision())
        } else {
            params.r
        },
        key_bits: key_bytes * 8,
        streams,
        strings,
        files,
        metadata: params.encrypt_metadata,
        permissions: Permissions::from_raw(hp.p),
        opened_by,
    }
}

/// The document's permission flags, given how far authentication got.
///
/// An unencrypted document permits everything, and so does one opened with the
/// owner password: the flags remain in the file but no longer restrict.
#[must_use]
pub fn permissions(params: Option<&EncryptParams>, level: AuthLevel) -> Permissions {
    match (params, level) {
        (Some(p), AuthLevel::User) => Permissions::from_raw(p.p.unwrap_or(-1) as i32),
        _ => Permissions::all(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decrypt::CryptFilterParams;

    fn params_with_filters() -> EncryptParams {
        EncryptParams {
            v: Some(4),
            r: Some(4),
            stm_f: Some(b"StdCF".to_vec()),
            str_f: Some(b"StdCF".to_vec()),
            crypt_filters: vec![CryptFilterParams {
                name: b"StdCF".to_vec(),
                cfm: Some(b"AESV2".to_vec()),
                ..CryptFilterParams::default()
            }],
            ..EncryptParams::default()
        }
    }

    #[test]
    fn crypt_filters_resolve_through_cf() {
        let hp = to_handler_params(&params_with_filters());
        assert_eq!(hp.stream_method, CryptMethod::AesV2);
        assert_eq!(hp.string_method, CryptMethod::AesV2);
    }

    #[test]
    fn identity_is_never_looked_up() {
        let mut p = params_with_filters();
        p.stm_f = Some(b"Identity".to_vec());
        let hp = to_handler_params(&p);
        assert_eq!(hp.stream_method, CryptMethod::Identity);
        assert_eq!(hp.string_method, CryptMethod::AesV2, "/StrF is unaffected");
    }

    #[test]
    fn a_missing_filter_name_defaults_to_identity() {
        let mut p = params_with_filters();
        p.stm_f = None;
        p.str_f = Some(b"NoSuchFilter".to_vec());
        let hp = to_handler_params(&p);
        assert_eq!(hp.stream_method, CryptMethod::Identity);
        assert_eq!(hp.string_method, CryptMethod::Identity);
    }

    #[test]
    fn before_v4_everything_is_rc4() {
        let p = EncryptParams {
            v: Some(2),
            r: Some(3),
            ..EncryptParams::default()
        };
        let hp = to_handler_params(&p);
        assert_eq!(hp.stream_method, CryptMethod::Rc4);
        assert_eq!(hp.string_method, CryptMethod::Rc4);
    }

    /// `/EFF` says something where there are crypt filters, it names one of
    /// them or none at all, and that is not what `/StmF` names.
    #[test]
    fn embedded_files_have_the_filter_that_eff_names_where_it_is_another() {
        let name = |name: &str| name.as_bytes().to_vec();
        let filter = |of: &str, cfm: &str| CryptFilterParams {
            name: name(of),
            cfm: Some(name(cfm)),
            ..CryptFilterParams::default()
        };
        for (v, stm_f, eff, expected) in [
            (4, Some("StdCF"), Some("Files"), Some(CryptMethod::Rc4)),
            (4, None, Some("StdCF"), Some(CryptMethod::AesV2)),
            (
                4,
                Some("StdCF"),
                Some("Identity"),
                Some(CryptMethod::Identity),
            ),
            (4, Some("StdCF"), Some("StdCF"), None),
            (4, None, Some("Identity"), None),
            (4, Some("StdCF"), Some("Nowhere"), None),
            (4, Some("StdCF"), None, None),
            (2, Some("StdCF"), Some("Files"), None),
        ] {
            let params = EncryptParams {
                v: Some(v),
                stm_f: stm_f.map(name),
                eff: eff.map(name),
                crypt_filters: vec![filter("StdCF", "AESV2"), filter("Files", "V2")],
                ..EncryptParams::default()
            };
            let found = files_filter(&params).map(|(method, _)| method);
            assert_eq!(found, expected, "/V {v}, /StmF {stm_f:?}, /EFF {eff:?}");
        }
    }

    /// A file key is as long as what derives it makes it, whatever the entry
    /// that says so leaves out.
    #[test]
    fn a_file_key_is_as_long_as_its_handler_makes_it() {
        for (filter, v, length, cfm, expected) in [
            ("Standard", 1, None, "V2", 5),
            ("Standard", 2, Some(128), "V2", 16),
            ("Standard", 5, Some(256), "AESV3", 32),
            ("Adobe.PubSec", 2, Some(128), "V2", 16),
            ("Adobe.PubSec", 4, Some(160), "V2", 20),
            ("Adobe.PubSec", 5, None, "AESV3", 32),
            ("Vendor.Secure", 2, Some(56), "V2", 7),
            // Table 20 has /Length for /V 2 and 3 alone.
            ("Vendor.Secure", 4, None, "AESV2", 16),
            ("Vendor.Secure", 5, None, "AESV3", 32),
        ] {
            let params = EncryptParams {
                filter: Some(filter.as_bytes().to_vec()),
                v: Some(v),
                length,
                stm_f: Some(b"F".to_vec()),
                crypt_filters: vec![CryptFilterParams {
                    name: b"F".to_vec(),
                    cfm: Some(cfm.as_bytes().to_vec()),
                    ..CryptFilterParams::default()
                }],
                ..EncryptParams::default()
            };
            let what = format!("{filter}, /V {v}");
            let bits = report(&params, None, None).key_bits;
            assert_eq!(bits, expected * 8, "{what}");
            let refused = authenticate_with_file_key(&params, &vec![0; expected + 1]);
            let found = expected + 1;
            let too_long = FileKeyError::WrongLength { expected, found };
            assert_eq!(refused.err(), Some(too_long), "{what}");
        }
    }

    /// What a password is tried as: itself first, no more than four times, and
    /// no byte string twice.
    #[test]
    fn a_password_is_tried_once_in_each_spelling_it_has() {
        use PasswordEncoding::{MacRoman, PdfDoc, Utf8, WinAnsi};
        let tried = |password: &str| spellings(password, 3).collect::<Vec<_>>();
        assert_eq!(tried("open"), [(Utf8, b"open".to_vec())]);
        assert_eq!(tried(""), [(Utf8, Vec::new())]);
        // PDFDocEncoding and code page 1252 agree on Latin-1's letters.
        assert_eq!(
            tried("d\u{e9}j\u{e0}"),
            [
                (Utf8, b"d\xc3\xa9j\xc3\xa0".to_vec()),
                (PdfDoc, b"d\xe9j\xe0".to_vec()),
                (MacRoman, b"d\x8ej\x88".to_vec()),
            ]
        );
        // And not on the euro, which MacRomanEncoding has no code for.
        assert_eq!(
            tried("\u{20ac}5"),
            [
                (Utf8, b"\xe2\x82\xac5".to_vec()),
                (PdfDoc, b"\xa05".to_vec()),
                (WinAnsi, b"\x805".to_vec()),
            ]
        );
        // All four: a dagger.
        assert_eq!(tried("\u{2020}").len(), 4);
        // No code in any of them, and revisions that take UTF-8 alone.
        assert_eq!(tried("\u{43f}\u{430}").len(), 1);
        for revision in [5, 6] {
            assert_eq!(spellings("d\u{e9}j\u{e0}", revision).count(), 1);
        }
        // What differs past the 32 bytes that are read is no other password.
        let long = format!("{}\u{e9}", "x".repeat(32));
        assert_eq!(tried(&long).len(), 1);
    }

    #[test]
    fn a_foreign_handler_is_refused_rather_than_guessed() {
        let p = EncryptParams {
            filter: Some(b"Adobe.PubSec".to_vec()),
            ..EncryptParams::default()
        };
        assert_eq!(
            authenticate(&p, "anything").err(),
            Some(AuthError::UnsupportedHandler)
        );
    }

    #[test]
    fn permissions_apply_only_under_user_authentication() {
        let p = EncryptParams {
            p: Some(-2056),
            ..EncryptParams::default()
        };
        assert!(!permissions(Some(&p), AuthLevel::User).print());
        assert!(
            permissions(Some(&p), AuthLevel::Owner).print(),
            "the owner password lifts restrictions"
        );
        assert!(permissions(None, AuthLevel::None).print());
    }
}
