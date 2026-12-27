//! FDF files that are encrypted, opened with their passwords.
//!
//! Feature documentation: `docs/features/forms.md`.
//!
//! A file of its own is encrypted by the `/Encrypt` entry of its trailer, as a document is
//! (7.6.1), and is opened as one. A file that is within another (`/EmbeddedFDFs`) may be so as
//! well, or else is encrypted from its first byte to its last, by a password alone, and the
//! dictionary of the stream it is in says so (`/EncryptionRevision`, 12.7.7.3.1 Table 244).
//!
//! The first kind has with it what tells the right password (7.6.3.4). The second has nothing of
//! that sort: whatever the password, bytes come out, and it is the right one if they begin as an
//! FDF file does or have the checksum that is stated of the file.

use tinker_pdf_cos::{
    embedded_file_info, encode_text_string, AuthError, CosDocument, FileChecksum,
};
use tinker_pdf_crypto::handler::form_data_key;
use tinker_pdf_crypto::rc4::rc4;

use super::file::FdfData;
use super::FormDataError;

/// How far into a file its header may be, for a reader that looks for it there.
const HEADER_WITHIN: usize = 1024;

/// The file that `bytes` are, opened with `password` where it does not open without one.
pub(super) fn opened(bytes: &[u8], password: Option<&str>) -> Result<CosDocument, FormDataError> {
    let doc = CosDocument::open(bytes.to_vec()).map_err(|_| FormDataError::NotFdf)?;
    if !doc.is_encrypted() {
        return Ok(doc);
    }
    // Nobody is asked for the password of a file that opens with the empty one (7.6.3.1).
    for password in password.into_iter().chain([""]) {
        match doc.authenticate(password) {
            Ok(_) => return Ok(doc),
            Err(AuthError::WrongPassword) => {}
            Err(_) => return Err(FormDataError::UnsupportedEncryption),
        }
    }
    Err(match password {
        Some(_) => FormDataError::WrongPassword,
        None => FormDataError::Encrypted,
    })
}

impl FdfData {
    /// Whether these are the bytes of an FDF file that is encrypted within another (12.7.7.3.1
    /// Table 244), which [`FdfData::read_with_password`] opens.
    ///
    /// One that is encrypted as a document is says so itself: [`FdfFile::read`] asks for its
    /// password, and [`FdfFile::read_with_password`] takes it.
    ///
    /// [`FdfFile::read`]: super::FdfFile::read
    /// [`FdfFile::read_with_password`]: super::FdfFile::read_with_password
    #[must_use]
    pub fn is_encrypted(&self) -> bool {
        self.encryption_revision().is_some()
    }

    /// The revision of the encryption that is stated of it, 0 for none that there is.
    fn encryption_revision(&self) -> Option<i64> {
        let (document, stream) = self.stream()?;
        let stream = document.get(stream).ok()?;
        let revision = document.intern(b"EncryptionRevision");
        let revision = document.resolve_key(stream.as_dict()?, revision);
        (!revision.is_null()).then(|| revision.as_int().unwrap_or(0))
    }

    /// The bytes of the FDF file that this is, decrypted with `password` where they
    /// [are encrypted](FdfData::is_encrypted), and as [`FdfData::read`] has them where not.
    ///
    /// The password is that of the file and not of the one it is within; it is taken in
    /// PDFDocEncoding, and in UTF-8 where that is not it. It is not kept.
    ///
    /// ```
    /// # use tinker_pdf::form_data::{FdfFile, FormDataError};
    /// # let mut plain = FdfFile::default();
    /// # plain.status = Some("Thank you".to_string());
    /// # let key = tinker_pdf_crypto::handler::form_data_key(b"open");
    /// # let sealed = tinker_pdf_crypto::rc4::rc4(&key, &plain.to_fdf());
    /// # let hex: String = sealed.iter().map(|byte| format!("{byte:02X}")).collect();
    /// # let file = format!(
    /// #     "%FDF-1.2\n1 0 obj\n<< /FDF << /EmbeddedFDFs [<< /Type /Filespec /F (inner.fdf) \
    /// #      /EF << /F 2 0 R >> >>] >> >>\nendobj\n2 0 obj\n<< /Type /EmbeddedFile \
    /// #      /EncryptionRevision 1 /Filter /ASCIIHexDecode /Length {} >>\nstream\n{hex}>\n\
    /// #      endstream\nendobj\ntrailer\n<< /Root 1 0 R >>\n%%EOF",
    /// #     hex.len() + 1
    /// # );
    /// # let file = FdfFile::read(file.as_bytes())?;
    /// // A file within another, which has a password of its own.
    /// let inner = file.embedded[0].data.as_ref().ok_or("it is elsewhere")?;
    /// assert!(inner.is_encrypted());
    /// assert_eq!(inner.read_with_password("guess"), Err(FormDataError::WrongPassword));
    /// let inner = FdfFile::read(&inner.read_with_password("open")?)?;
    /// assert_eq!(inner.status.as_deref(), Some("Thank you"));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`FormDataError::WrongPassword`] where what comes out neither begins as an FDF file does
    /// nor has the checksum that is stated of it (7.11.4 Table 46). A file whose very first bytes
    /// were damaged looks like that too, unless [`FdfData::checksum`] says that the bytes are
    /// what was written; one that was damaged further on is handed back, for
    /// [`FdfFile::read`](super::FdfFile::read) to say what is wrong with it.
    /// [`FormDataError::NotFdf`] for bytes that cannot be taken out of their stream, whatever the
    /// password, and [`FormDataError::UnsupportedEncryption`] for a revision other than 1, which
    /// is the only one that there is.
    pub fn read_with_password(&self, password: &str) -> Result<Vec<u8>, FormDataError> {
        let data = self.read().map_err(|_| FormDataError::NotFdf)?;
        match self.encryption_revision() {
            None => return Ok(data),
            Some(1) => {}
            Some(_) => return Err(FormDataError::UnsupportedEncryption),
        }
        let info = self
            .stream()
            .and_then(|(document, stream)| embedded_file_info(&**document, stream));
        let info = info.unwrap_or_default();
        let coded = encode_text_string(password, (1, 7)).bytes;
        for password in [&coded[..], password.as_bytes()] {
            let file = rc4(&form_data_key(password), &data);
            if begins_as_fdf(&file) || info.check(&file) == FileChecksum::Matches {
                return Ok(file);
            }
        }
        Err(FormDataError::WrongPassword)
    }
}

/// Whether `file` has the header of an FDF file (12.7.7.2.2) where one is looked for.
fn begins_as_fdf(file: &[u8]) -> bool {
    let start = file.get(..HEADER_WITHIN).unwrap_or(file);
    start.windows(5).any(|bytes| bytes == b"%FDF-")
}
