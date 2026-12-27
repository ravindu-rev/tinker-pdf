//! Unencrypted wrappers (ISO 32000-2 7.6.7): a document anybody can open that
//! carries one not everybody can.
//!
//! A document encrypted by a handler that few readers have opens nowhere else,
//! and says nothing of why. A wrapper is a cover: a page or two that a reader
//! shows, telling its user what this is and what to open it with, and the
//! encrypted document whole beside them, as an embedded file. [`wrap`] makes a
//! wrapper of a cover document, and [`crate::Document::encrypted_payload`] finds
//! what one carries.
//!
//! # What makes one
//!
//! 7.6.7, as the PDF Association's approved errata quote it, has the producer of
//! a wrapper write
//!
//! - the encrypted document as an embedded file, in the catalog's `/Names
//!   /EmbeddedFiles` and in its `/AF`, whose file specification says
//!   `/AFRelationship /EncryptedPayload` and has an encrypted payload dictionary,
//!   `/EP`, "with details of the cryptographic filter needed to decrypt" it;
//! - a `/Collection` that has it for its initial document and is hidden (`/View
//!   /H`), so that a reader which can decrypt it shows it, and any other shows
//!   the cover and not a list of files.
//!
//! The clause's rule that it be the only embedded file is struck (issue 529), so
//! what the cover has of its own stays. And 7.7.4 has the name it is filed under
//! not be its own, or made of it, since the wrapper tells that name to anybody:
//! [`NewEncryptedPayload`] gives it one that says nothing.
//!
//! What names `/EP` is to have for the filter (`/Subtype`) and its version is
//! Table 28's to say, which the errata do not quote: they are the caller's to
//! give, and are read back as they are.

use tinker_pdf_cos::collection::PortfolioView;
use tinker_pdf_cos::{
    AttachError, DocumentEditor, EmbeddedFile, ObjRef, PayloadEncryption, PortfolioError,
    SaveRefusal,
};

use crate::Document;

/// An encrypted document for a wrapper to carry.
///
/// ```
/// # use tinker_pdf::wrapper::{self, NewEncryptedPayload, WrapError};
/// # use tinker_pdf::{Document, DocumentBuilder, Encryption, PayloadEncryption, WriteOptions};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let plain = Document::open(builder.finish())?;
/// # let encryption = Encryption {
/// #     user_password: "open".into(),
/// #     owner_password: "own".into(),
/// #     permissions: -1,
/// #     entropy: [7; 48],
/// # };
/// # let encryption = Some(encryption);
/// # let sealed = plain.editor().save(&WriteOptions { encryption, ..WriteOptions::default() });
/// # let mut editor = plain.editor();
/// let payload = NewEncryptedPayload::new(sealed, PayloadEncryption::new("Standard"))
///     .named("for-the-board.pdf")
///     .description("Opens with the password that was sent to you");
/// wrapper::wrap(&mut editor, &payload)?;
/// let version = (2, 0);
/// let wrapped = Document::open(editor.save(&WriteOptions { version, ..Default::default() }))?;
/// // What anybody sees of it.
/// let listed = &wrapped.attachments()[0];
/// assert_eq!(listed.filename, "for-the-board.pdf");
/// assert_eq!(listed.description, payload.description);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct NewEncryptedPayload {
    /// The name it is filed under and offered as: `payload.pdf`, unless the
    /// caller has another. Anybody can read it, so it is not to be the document's
    /// own, nor to be made of that (7.7.4).
    pub name: String,
    /// The encrypted document, whole.
    pub data: Vec<u8>,
    /// What `/EP` says of how it is encrypted.
    pub encryption: PayloadEncryption,
    /// What the file is, for whoever sees it listed (`/Desc`).
    pub description: Option<String>,
}

impl NewEncryptedPayload {
    /// `data`, an encrypted PDF, and what is to be said of how it is encrypted.
    #[must_use]
    pub fn new(data: Vec<u8>, encryption: PayloadEncryption) -> NewEncryptedPayload {
        NewEncryptedPayload {
            name: "payload.pdf".to_owned(),
            data,
            encryption,
            description: None,
        }
    }

    /// The same under `name` ([`NewEncryptedPayload::name`]).
    #[must_use]
    pub fn named(mut self, name: &str) -> NewEncryptedPayload {
        self.name = name.to_owned();
        self
    }

    /// The same with a description.
    #[must_use]
    pub fn description(mut self, text: &str) -> NewEncryptedPayload {
        self.description = Some(text.to_owned());
        self
    }
}

/// Why a document was not made a wrapper. Nothing was written then.
///
/// ```
/// # use tinker_pdf::wrapper::{self, NewEncryptedPayload, WrapError};
/// # use tinker_pdf::{Document, DocumentBuilder, PayloadEncryption};
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let plain = builder.finish();
/// # let mut editor = Document::open(plain.clone())?.editor();
/// // A document that opens to anybody needs no wrapper, and is not hidden in one.
/// let payload = NewEncryptedPayload::new(plain, PayloadEncryption::new("Standard"));
/// let refused = wrapper::wrap(&mut editor, &payload);
/// assert_eq!(refused, Err(WrapError::NotEncrypted));
/// assert!(!editor.is_dirty());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum WrapError {
    /// The cover is encrypted itself, and would open to nobody the wrapper is
    /// for.
    ///
    /// Remedy: give a cover that opens without a password.
    CoverEncrypted,
    /// What was to be carried is not an encrypted PDF: it does not open as one,
    /// or it opens to anybody.
    ///
    /// Remedy: encrypt the document that is to be carried first.
    NotEncrypted,
    /// `/Subtype` or `/Version` cannot be a name: it is empty, or has a NUL.
    ///
    /// Remedy: give a name that says something, without a NUL.
    Name,
    /// The file could not be attached.
    File(AttachError),
    /// The document's collection could not be written.
    Portfolio(PortfolioError),
}

impl core::fmt::Display for WrapError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            WrapError::CoverEncrypted => f.write_str("the cover document is encrypted itself"),
            WrapError::NotEncrypted => f.write_str("what is to be carried is not an encrypted PDF"),
            WrapError::Name => f.write_str("the payload's subtype or version cannot be a name"),
            WrapError::File(error) => error.fmt(f),
            WrapError::Portfolio(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for WrapError {}

impl From<AttachError> for WrapError {
    fn from(error: AttachError) -> WrapError {
        WrapError::File(error)
    }
}

impl From<PortfolioError> for WrapError {
    fn from(error: PortfolioError) -> WrapError {
        WrapError::Portfolio(error)
    }
}

/// Makes the document `editor` edits a wrapper that carries `payload`: its pages
/// the cover, and the encrypted document an embedded file beside them.
///
/// Files the document has already stay, and what it was as a portfolio it stays,
/// but for the one that is opened first and for the files being hidden. The
/// entries are PDF 2.0's, so it is saved as that
/// ([`crate::WriteOptions::version`]), and without encryption.
///
/// Returns the embedded file's stream.
///
/// ```
/// use tinker_pdf::wrapper::{self, NewEncryptedPayload};
/// use tinker_pdf::{Document, DocumentBuilder, Encryption, PayloadEncryption, WriteOptions};
///
/// # let mut secret = DocumentBuilder::new();
/// # secret.add_page(200.0, 100.0, |_| {});
/// # let secret = Document::open(secret.finish())?;
/// let sealed = secret.editor().save(&WriteOptions {
///     encryption: Some(Encryption {
///         user_password: "open".into(),
///         owner_password: "own".into(),
///         permissions: -1,
///         entropy: [7; 48],
///     }),
///     ..WriteOptions::default()
/// });
///
/// // A page that says what is in it, for readers that cannot open the other.
/// # let mut cover = DocumentBuilder::new();
/// # cover.add_page(200.0, 100.0, |_| {});
/// # let mut editor = Document::open(cover.finish())?.editor();
/// let encryption = PayloadEncryption::new("Standard");
/// wrapper::wrap(&mut editor, &NewEncryptedPayload::new(sealed.clone(), encryption))?;
/// let version = (2, 0);
/// let wrapped = editor.save(&WriteOptions { version, ..WriteOptions::default() });
///
/// let wrapped = Document::open(wrapped)?;
/// let found = wrapped.encrypted_payload().ok_or("it carries none")?;
/// assert_eq!(found.subtype.as_deref(), Some("Standard"));
/// let carried = wrapped.embedded_file_data(found.stream.ok_or("not in the file")?)?.data;
/// assert!(carried == sealed);
/// Document::open(carried)?.authenticate("open")?;
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
/// [`WrapError`], and then nothing was written.
pub fn wrap(
    editor: &mut DocumentEditor,
    payload: &NewEncryptedPayload,
) -> Result<ObjRef, WrapError> {
    let _entry = editor.enter("wrapper::wrap");
    if editor.check_decrypt() != Err(SaveRefusal::NotEncrypted) {
        return Err(WrapError::CoverEncrypted);
    }
    let is_name = |text: &str| !text.is_empty() && !text.contains('\0');
    let PayloadEncryption {
        subtype, version, ..
    } = &payload.encryption;
    if !is_name(subtype) || !version.as_deref().is_none_or(is_name) {
        return Err(WrapError::Name);
    }
    let carried = Document::open(payload.data.clone());
    if !carried.is_ok_and(|document| document.archive().is_none() && document.is_encrypted()) {
        return Err(WrapError::NotEncrypted);
    }

    let file = EmbeddedFile {
        // 7.7.4: the name in the tree matches the file specification's.
        name: payload.name.clone(),
        filename: payload.name.clone(),
        description: payload.description.clone(),
        mime_type: Some("application/pdf".to_owned()),
        data: payload.data.clone(),
        ..EmbeddedFile::default()
    };
    editor.transaction(|editor| {
        let stream = editor.attach_encrypted_payload(&file, &payload.encryption)?;
        let mut portfolio = tinker_pdf_cos::collection::portfolio(editor).unwrap_or_default();
        portfolio.view = PortfolioView::Hidden;
        portfolio.initial = Some(file.name.clone());
        editor.set_portfolio(Some(&portfolio))?;
        Ok(stream)
    })
}
