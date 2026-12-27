//! Encryption older than revision 6, for a save whose readers know no newer
//! one: what is asked for, and what is weak about it.
//!
//! It is a type of its own rather than a revision in [`Encryption`], so that
//! nobody comes to it by leaving a field as it was: whoever writes it has named
//! a cipher of twenty years ago, and is told what is wrong with it.

use super::Encryption;
use crate::text_string::pdf_doc_code;

/// The encryptions before revision 6 that a save can be asked for.
///
/// Revision 5 is not one of them and is not offered: it was withdrawn before
/// ISO 32000 had it (`docs/pdf20-deltas.md`).
///
/// ```
/// # use tinker_pdf_cos::{EncryptionWeakness, LegacyCipher};
/// // Which of them a program offers that wants no key that can be found by trying them all.
/// let all = [LegacyCipher::Rc4Of40Bits, LegacyCipher::Rc4Of128Bits, LegacyCipher::Aes128];
/// let is_short = |cipher: &LegacyCipher| {
///     cipher.weaknesses().contains(&EncryptionWeakness::KeyOf40Bits)
/// };
/// let offered: Vec<LegacyCipher> = all.into_iter().filter(|cipher| !is_short(cipher)).collect();
/// assert_eq!(offered, [LegacyCipher::Rc4Of128Bits, LegacyCipher::Aes128]);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum LegacyCipher {
    /// RC4 under a key of 40 bits: `/V 1` and `/R 2`, which every reader knows.
    Rc4Of40Bits,
    /// RC4 under a key of 128 bits: `/V 2` and `/R 3`, from PDF 1.4 on.
    Rc4Of128Bits,
    /// AES in CBC mode under a key of 128 bits, by a crypt filter: `/V 4` and
    /// `/R 4`, from PDF 1.6 on.
    Aes128,
}

/// What is weak about an encryption a save was asked for.
///
/// Remedy: encrypt at revision 6 (`Encryption`), with AES and a key of 256
/// bits. The older ones are for a reader that has nothing else.
///
/// ```
/// # use tinker_pdf_cos::{EncryptionWeakness, LegacyCipher};
/// // What somebody is told who asks for an encryption that old readers know.
/// let warnings: Vec<EncryptionWeakness> = LegacyCipher::Aes128.weaknesses();
/// assert_eq!(warnings, [EncryptionWeakness::PasswordsByMd5]);
/// let told: Vec<String> = warnings.iter().map(|weakness| weakness.to_string()).collect();
/// assert!(told[0].contains("MD5"));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum EncryptionWeakness {
    /// The file key has 40 bits. That is few enough to try them all: the file
    /// opens to anybody who wants it to, whatever its passwords are.
    KeyOf40Bits,
    /// The cipher is RC4. Every string of an object, and its stream, is XORed
    /// with the same bytes, so that any two of them tell of each other; its
    /// output is told from noise; and a bit changed in the file is that bit
    /// changed in what is read from it.
    Rc4,
    /// The passwords are made into the key by MD5, fifty-one times at the most,
    /// so that a guess costs next to nothing: a password that can be guessed
    /// will be.
    PasswordsByMd5,
}

impl core::fmt::Display for EncryptionWeakness {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            EncryptionWeakness::KeyOf40Bits => "the file key has 40 bits, few enough to try all",
            EncryptionWeakness::Rc4 => "the cipher is RC4",
            EncryptionWeakness::PasswordsByMd5 => {
                "the passwords are hashed by MD5, so that guessing one costs next to nothing"
            }
        })
    }
}

impl LegacyCipher {
    /// What is weak about it, the worst first. Never empty.
    #[must_use]
    pub fn weaknesses(self) -> Vec<EncryptionWeakness> {
        use EncryptionWeakness::{KeyOf40Bits, PasswordsByMd5, Rc4};
        match self {
            LegacyCipher::Rc4Of40Bits => vec![KeyOf40Bits, Rc4, PasswordsByMd5],
            LegacyCipher::Rc4Of128Bits => vec![Rc4, PasswordsByMd5],
            LegacyCipher::Aes128 => vec![PasswordsByMd5],
        }
    }
}

/// An encryption older than revision 6 ([`super::WriteOptions::legacy_encryption`]).
///
/// Weaker than what a save writes without it, in ways its cipher names
/// ([`LegacyCipher::weaknesses`]). It is for a reader that stops at PDF 1.6 and
/// for nothing else.
///
/// ```
/// # use std::sync::Arc;
/// # use tinker_pdf_cos::{
/// #     CosDocument, DocumentBuilder, DocumentEditor, Encryption, EncryptionCipher,
/// #     LegacyCipher, LegacyEncryption, WriteOptions,
/// # };
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// # let editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
/// # let encryption = Encryption {
/// #     user_password: "read".to_string(),
/// #     owner_password: "own".to_string(),
/// #     permissions: -4,
/// #     entropy: [7; 48],
/// # };
/// let old = LegacyEncryption::new(LegacyCipher::Aes128, encryption)?;
/// assert_eq!((old.cipher(), old.permissions()), (LegacyCipher::Aes128, -4));
/// let options = WriteOptions { legacy_encryption: Some(old), ..WriteOptions::default() };
/// let saved = CosDocument::open(editor.save(&options))?;
/// let report = saved.encryption().ok_or("not encrypted")?;
/// assert_eq!((report.streams, report.key_bits), (EncryptionCipher::Aes128, 128));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone)]
pub struct LegacyEncryption {
    cipher: LegacyCipher,
    encryption: Encryption,
    /// The two passwords as they are used: in PDFDocEncoding.
    user: Vec<u8>,
    owner: Vec<u8>,
}

impl core::fmt::Debug for LegacyEncryption {
    /// Neither password is printed.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("LegacyEncryption")
            .field("cipher", &self.cipher)
            .field("encryption", &self.encryption)
            .finish_non_exhaustive()
    }
}

/// Why a password cannot be written before revision 5, where it is bytes: it has
/// a character that PDFDocEncoding, the encoding it is written in, has no code
/// for.
///
/// Which character is said by its place, counting from zero, and not by itself:
/// an error is a thing that gets logged.
///
/// Remedy: choose a password of the characters that PDFDocEncoding has, or
/// encrypt at revision 6 (`Encryption`), which takes any.
///
/// ```
/// # use tinker_pdf_cos::{Encryption, LegacyCipher, LegacyEncryption, LegacyPasswordError};
/// let encryption = Encryption {
///     user_password: "stra\u{df}e \u{416}".to_string(),
///     owner_password: String::new(),
///     permissions: -4,
///     entropy: [7; 48],
/// };
/// // The character at place 7, counted from zero, is one that they have no way to write.
/// let refused = LegacyEncryption::new(LegacyCipher::Rc4Of128Bits, encryption);
/// assert_eq!(refused.err(), Some(LegacyPasswordError::User { character: 7 }));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum LegacyPasswordError {
    /// The user password has one.
    User {
        /// Where in it.
        character: usize,
    },
    /// The owner password has one.
    Owner {
        /// Where in it.
        character: usize,
    },
}

impl core::fmt::Display for LegacyPasswordError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let (whose, character) = match self {
            LegacyPasswordError::User { character } => ("user", character),
            LegacyPasswordError::Owner { character } => ("owner", character),
        };
        write!(
            f,
            "character {character} of the {whose} password has no code in PDFDocEncoding, which \
             a password older than revision 5 is written in"
        )
    }
}

impl std::error::Error for LegacyPasswordError {}

impl LegacyEncryption {
    /// `encryption`'s passwords and permissions under `cipher`.
    ///
    /// Its entropy is what the file's identifier is made of, which goes into the
    /// key: two files with one password have two keys. A password is bytes before
    /// revision 5, of which the first 32 count (Algorithm 2 step (a)), and it is
    /// written in PDFDocEncoding, PDF's own encoding of text a byte to a character
    /// (7.9.2.2).
    ///
    /// # Errors
    /// [`LegacyPasswordError`] for a password that has no spelling in
    /// PDFDocEncoding: written in another, it would open the file in some
    /// readers and not in others.
    pub fn new(
        cipher: LegacyCipher,
        encryption: Encryption,
    ) -> Result<LegacyEncryption, LegacyPasswordError> {
        let spelled = |password: &str| {
            let mut out = Vec::with_capacity(password.len());
            for (at, c) in password.chars().enumerate() {
                out.push(pdf_doc_code(c).ok_or(at)?);
            }
            Ok(out)
        };
        let user = spelled(&encryption.user_password)
            .map_err(|character| LegacyPasswordError::User { character })?;
        let owner = spelled(&encryption.owner_password)
            .map_err(|character| LegacyPasswordError::Owner { character })?;
        Ok(LegacyEncryption {
            cipher,
            encryption,
            user,
            owner,
        })
    }

    /// The cipher it was made with.
    #[must_use]
    pub fn cipher(&self) -> LegacyCipher {
        self.cipher
    }

    /// The permission bits, as `/P` stores them.
    #[must_use]
    pub fn permissions(&self) -> i32 {
        self.encryption.permissions
    }

    pub(super) fn user(&self) -> &[u8] {
        &self.user
    }

    pub(super) fn owner(&self) -> &[u8] {
        &self.owner
    }

    pub(super) fn entropy(&self) -> &[u8; 48] {
        &self.encryption.entropy
    }
}
