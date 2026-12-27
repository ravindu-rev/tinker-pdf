//! The encryption seam (7.6).
//!
//! This module owns the call sites and their exemptions, not a single cipher.
//! Strings decrypt when their containing indirect object loads, streams
//! decrypt in [`crate::CosDocument::stream_raw`] and
//! [`crate::CosDocument::stream_decoded`], and three things are never handed
//! to a decryptor at all (7.6.2): the `/Encrypt` dictionary itself,
//! cross-reference streams, and strings inside object streams — the object
//! stream was decrypted as a whole, so its contents already are.
//!
//! Until a document is opened there is no decryptor of its own, and its strings
//! read as empty ([`NoKey`]), but to an editor, which writes back what it reads.
//!
//! [`EncryptParams`] is the handoff to `docs/features/encryption.md`: plain
//! integers, booleans and byte strings, no COS types, because
//! `tinker-pdf-crypto` is a leaf crate.

use crate::name::Name;
use crate::object::{Dict, ObjRef, Object};

/// What decrypts a document's strings and streams.
///
/// Implementations are supplied by the security handler; this crate ships
/// only [`IdentityDecryptor`] and the wiring. A decryptor is called once per
/// string with the *containing indirect object's* reference, because the
/// standard security handler salts the object key with it (7.6.2).
pub trait Decryptor: Send + Sync {
    /// Decrypts one string, given the indirect object it was found in.
    fn decrypt_string(&self, containing: ObjRef, data: &[u8]) -> Vec<u8>;

    /// Decrypts one stream's raw bytes.
    fn decrypt_stream(&self, r: ObjRef, data: &[u8]) -> Vec<u8>;

    /// Decrypts the raw bytes of an embedded file stream (7.11.4), which a
    /// document may have under a crypt filter of its own (7.6.5, Table 20's
    /// `/EFF`): as any other stream's, unless the decryptor says otherwise.
    fn decrypt_file(&self, r: ObjRef, data: &[u8]) -> Vec<u8> {
        self.decrypt_stream(r, data)
    }
}

/// The decryptor of an unencrypted document: bytes through unchanged.
///
/// Also the default for an encrypted document until a security handler is
/// installed, which is why every tier of the stream API works — and returns
/// ciphertext — before a password is supplied.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IdentityDecryptor;

impl Decryptor for IdentityDecryptor {
    fn decrypt_string(&self, _containing: ObjRef, data: &[u8]) -> Vec<u8> {
        data.to_vec()
    }

    fn decrypt_stream(&self, _r: ObjRef, data: &[u8]) -> Vec<u8> {
        data.to_vec()
    }
}

/// What the strings of an encrypted document are read through that nobody has opened:
/// none says anything, whatever its cipher made of it.
///
/// Empty rather than absent, as what a host cannot decrypt is: that there is a title,
/// a script or a checksum is told by the file, and only what it says is not.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct NoKey;

impl Decryptor for NoKey {
    fn decrypt_string(&self, _containing: ObjRef, _data: &[u8]) -> Vec<u8> {
        Vec::new()
    }

    fn decrypt_stream(&self, _r: ObjRef, _data: &[u8]) -> Vec<u8> {
        Vec::new()
    }
}

/// One entry of the `/CF` crypt-filter dictionary (7.6.5), as plain values.
///
/// ```
/// # use tinker_pdf_cos::{CosDocument, CryptFilterParams};
/// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/encrypted-aes256.pdf");
/// # let document = CosDocument::open(std::fs::read(file)?)?;
/// let params = document.encrypt_params().ok_or("not encrypted")?;
/// // The filter that the streams go through, and the method it is of.
/// let is_of_streams = |filter: &&CryptFilterParams| Some(&filter.name) == params.stm_f.as_ref();
/// let filter = params.crypt_filters.iter().find(is_of_streams).ok_or("none is named")?;
/// assert_eq!(filter.cfm.as_deref(), Some(&b"AESV3"[..]));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CryptFilterParams {
    /// The filter's name in `/CF`, e.g. `StdCF`.
    pub name: Vec<u8>,
    /// `/CFM`: `None`, `V2`, `AESV2`, `AESV3`.
    pub cfm: Option<Vec<u8>>,
    /// `/AuthEvent`: `DocOpen` or `EFOpen`.
    pub auth_event: Option<Vec<u8>>,
    /// `/Length`, in bytes or bits depending on the producer — 7.6.5 is
    /// ambiguous and both spellings occur, so the raw number is passed on.
    pub length: Option<i64>,
    /// `/Recipients`: this filter's own CMS envelopes, when the public-key
    /// handler puts them per-filter rather than on `/Encrypt` (7.6.5).
    ///
    /// Kept as the **stored bytes**, because 7.6.5's key derivation digests
    /// each envelope in full and in file order — a re-serialised one would be
    /// a different digest and therefore a different file key.
    pub recipients: Vec<Vec<u8>>,
}

/// Everything `/Encrypt` and `/ID` say, flattened to values a crate with no
/// PDF types can consume.
///
/// Absent entries stay `None`: applying the spec's defaults is the security
/// handler's job, because the defaults differ by `/V` and `/R`.
///
/// ```
/// # use tinker_pdf_cos::{CosDocument, EncryptParams};
/// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/encrypted-aes256.pdf");
/// # let document = CosDocument::open(std::fs::read(file)?)?;
/// let params: &EncryptParams = document.encrypt_params().ok_or("not encrypted")?;
/// // What the file says before anybody has opened it: whose handler it is, and which version.
/// assert_eq!(params.filter.as_deref(), Some(&b"Standard"[..]));
/// assert_eq!((params.v, params.r), (Some(5), Some(6)));
/// assert_eq!(params.u.as_ref().map(|user| user.len()), Some(48));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EncryptParams {
    /// The indirect object the `/Encrypt` dictionary lives in, when it is
    /// indirect. Its own strings are never decrypted (7.6.2).
    pub encrypt_ref: Option<ObjRef>,
    /// `/Filter`: the security handler's name, e.g. `Standard`.
    pub filter: Option<Vec<u8>>,
    /// `/SubFilter`.
    pub sub_filter: Option<Vec<u8>>,
    /// `/V`, the algorithm selector (7.6.1 Table 20).
    pub v: Option<i64>,
    /// `/R`, the standard handler's revision (7.6.4.4 Table 21).
    pub r: Option<i64>,
    /// `/Length`, the key length in bits.
    pub length: Option<i64>,
    /// `/P`, the permission flags, as the signed integer the file stores.
    pub p: Option<i64>,
    /// `/O`, the owner password entry.
    pub o: Option<Vec<u8>>,
    /// `/U`, the user password entry.
    pub u: Option<Vec<u8>>,
    /// `/OE` (revision 6).
    pub oe: Option<Vec<u8>>,
    /// `/UE` (revision 6).
    pub ue: Option<Vec<u8>>,
    /// `/Perms` (revision 6).
    pub perms: Option<Vec<u8>>,
    /// `/EncryptMetadata`, whose default is true: the `/Encrypt` dictionary's,
    /// or, for a public-key handler, that of the crypt filter `/StmF` names
    /// (7.6.5 Table 27) where the filter has one.
    pub encrypt_metadata: bool,
    /// `/StmF`, the crypt filter for streams.
    pub stm_f: Option<Vec<u8>>,
    /// `/StrF`, the crypt filter for strings.
    pub str_f: Option<Vec<u8>>,
    /// `/EFF`, the crypt filter for embedded file streams.
    pub eff: Option<Vec<u8>>,
    /// `/CF`, in file order.
    pub crypt_filters: Vec<CryptFilterParams>,
    /// The first element of the trailer's `/ID` array, which every key
    /// derivation before revision 6 mixes in (7.6.3.3).
    pub id_first: Option<Vec<u8>>,
    /// `/Recipients` on the `/Encrypt` dictionary itself, which is where the
    /// public-key handler puts them before `/V 4` (7.6.5).
    ///
    /// Stored bytes, for the reason [`CryptFilterParams::recipients`] gives.
    pub recipients: Vec<Vec<u8>>,
}

/// Pulls the scalars out of an already-resolved `/Encrypt` dictionary.
///
/// `names` supplies the symbols; `trailer` supplies `/ID`. Values are read
/// direct-only: an indirect `/V` is not a thing any producer emits, and
/// resolving one here would mean decrypting objects to learn how to decrypt
/// objects.
pub(crate) fn extract(
    encrypt: &Dict,
    encrypt_ref: Option<ObjRef>,
    trailer: &Dict,
    names: &crate::doc::DocNames,
) -> EncryptParams {
    let bytes = |d: &Dict, key: Name| d.get_string(key).map(|s| s.bytes.clone());
    // 7.6.5's `/Recipients` is an array of byte strings, each a CMS envelope.
    // Their **order matters**: the key derivation digests them in the order the
    // file lists them, so a reader that sorted or deduplicated them would
    // compute a different key and simply fail to open the document.
    let strings = |d: &Dict, key: Name| -> Vec<Vec<u8>> {
        d.get_array(key)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| match item {
                        Object::String(s) => Some(s.bytes.clone()),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    let name_bytes = |d: &Dict, key: Name| -> Option<Vec<u8>> {
        match d.get(key) {
            // /Filter and /StmF are names; a few producers write them as
            // strings. Both spellings decode to the same bytes.
            Some(Object::Name(n)) => names.table.bytes(*n).map(|b| b.to_vec()),
            Some(Object::String(s)) => Some(s.bytes.clone()),
            _ => None,
        }
    };

    let v = encrypt.get_int(names.v);
    let stm_f = name_bytes(encrypt, names.stm_f);
    // Table 21 has /EncryptMetadata among the standard handler's entries of
    // /Encrypt, and Table 27 among the public-key handlers' entries of the
    // crypt filter that /StmF names. A filter is one of theirs by its
    // /Recipients, which that table requires, so nothing a standard document
    // says in a crypt filter is read here.
    let mut filters_word = None;
    let mut crypt_filters = Vec::new();
    if let Some(cf) = encrypt.get_dict(names.cf) {
        for (key, value) in cf.iter() {
            let Some(entry) = value.as_dict() else {
                continue;
            };
            let name = names
                .table
                .bytes(*key)
                .map(|b| b.to_vec())
                .unwrap_or_default();
            if v.unwrap_or(0) >= 4
                && stm_f.as_deref() == Some(&name[..])
                && entry.get(names.recipients).is_some()
            {
                filters_word = entry.get_bool(names.encrypt_metadata);
            }
            crypt_filters.push(CryptFilterParams {
                name,
                cfm: name_bytes(entry, names.cfm),
                auth_event: name_bytes(entry, names.auth_event),
                length: entry.get_int(Name::LENGTH),
                recipients: strings(entry, names.recipients),
            });
        }
    }

    let id_first = match trailer.get_array(Name::ID).and_then(<[Object]>::first) {
        Some(Object::String(s)) => Some(s.bytes.clone()),
        _ => None,
    };

    EncryptParams {
        encrypt_ref,
        filter: name_bytes(encrypt, Name::FILTER),
        sub_filter: name_bytes(encrypt, names.sub_filter),
        v,
        r: encrypt.get_int(names.r),
        length: encrypt.get_int(Name::LENGTH),
        p: encrypt.get_int(names.p),
        o: bytes(encrypt, names.o),
        u: bytes(encrypt, names.u),
        oe: bytes(encrypt, names.oe),
        ue: bytes(encrypt, names.ue),
        perms: bytes(encrypt, names.perms),
        // Both tables: the default is true.
        encrypt_metadata: filters_word
            .or_else(|| encrypt.get_bool(names.encrypt_metadata))
            .unwrap_or(true),
        stm_f,
        str_f: name_bytes(encrypt, names.str_f),
        eff: name_bytes(encrypt, names.eff),
        recipients: strings(encrypt, names.recipients),
        crypt_filters,
        id_first,
    }
}

/// Rewrites every string inside `object` in place (7.6.2).
///
/// Recursion is bounded by [`crate::limits::MAX_NEST_DEPTH`], which the object
/// parser already enforced when it built this value, so the bound is a belt
/// on top of braces rather than the only guard.
pub(crate) fn decrypt_strings(object: &mut Object, containing: ObjRef, d: &dyn Decryptor) {
    decrypt_strings_at(object, containing, d, 0);
}

fn decrypt_strings_at(object: &mut Object, containing: ObjRef, d: &dyn Decryptor, depth: u32) {
    if depth > crate::limits::MAX_NEST_DEPTH {
        return;
    }
    match object {
        Object::String(s) => s.bytes = d.decrypt_string(containing, &s.bytes),
        Object::Array(items) => {
            for item in items {
                decrypt_strings_at(item, containing, d, depth + 1);
            }
        }
        Object::Dict(dict) => {
            for value in dict.values_mut() {
                decrypt_strings_at(value, containing, d, depth + 1);
            }
        }
        Object::Stream(stream) => {
            for value in stream.dict.values_mut() {
                decrypt_strings_at(value, containing, d, depth + 1);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::PdfString;

    struct Upper;

    impl Decryptor for Upper {
        fn decrypt_string(&self, _containing: ObjRef, data: &[u8]) -> Vec<u8> {
            data.to_ascii_uppercase()
        }
        fn decrypt_stream(&self, _r: ObjRef, data: &[u8]) -> Vec<u8> {
            data.to_ascii_uppercase()
        }
    }

    #[test]
    fn identity_is_the_identity() {
        let d = IdentityDecryptor;
        assert_eq!(d.decrypt_string(ObjRef::new(1, 0), b"abc"), b"abc");
        assert_eq!(d.decrypt_stream(ObjRef::new(1, 0), b"abc"), b"abc");
    }

    #[test]
    fn strings_decrypt_at_every_depth() {
        let mut inner = Dict::new();
        inner.insert(
            Name::TYPE,
            Object::String(PdfString::literal(b"deep".to_vec())),
        );
        let mut object = Object::Array(vec![
            Object::String(PdfString::literal(b"top".to_vec())),
            Object::Dict(inner),
            Object::Int(3),
        ]);
        decrypt_strings(&mut object, ObjRef::new(4, 0), &Upper);
        let items = object.as_array().expect("an array");
        assert_eq!(
            items[0].as_string().map(|s| s.bytes.clone()),
            Some(b"TOP".to_vec())
        );
        assert_eq!(
            items[1]
                .as_dict()
                .and_then(|d| d.get_string(Name::TYPE))
                .map(|s| s.bytes.clone()),
            Some(b"DEEP".to_vec())
        );
        assert_eq!(items[2], Object::Int(3));
    }
}
