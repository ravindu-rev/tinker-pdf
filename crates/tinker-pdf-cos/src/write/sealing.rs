//! Encryption on the way out (7.6): the ciphers a write seals strings and
//! streams with, and the `/Encrypt` dictionary that goes with a fresh one.

use tinker_pdf_crypto::aes::Aes;
use tinker_pdf_crypto::handler::{self, CryptMethod, HandlerParams};
use tinker_pdf_crypto::{AuthOutcome, FileKey};

use super::{Encryption, LegacyCipher, LegacyEncryption, WriteOptions};
use crate::name::{Name, NameTable};
use crate::object::{Dict, ObjRef, Object, PdfString};
use crate::work::{Counter, Work};

/// Encrypts strings and streams on the way out (7.6.2).
///
/// R6 only. Earlier revisions derive a key per object; R6 uses the file key
/// directly, which is why nothing here needs the generation number. The key
/// is expanded once, as the cipher is made, for every string and stream the
/// save seals, and the streams of a window are sealed side by side through
/// the AES core ([`ObjectCipher::encrypt_streams`]).
pub(crate) struct StreamCipher {
    /// The file key, expanded.
    aes: Aes,
    /// Seed for the per-object initialisation vectors.
    ///
    /// CBC needs a different IV per message or two identical plaintexts
    /// encrypt identically and the fact leaks. Derived from the file key and
    /// the object number rather than asked for separately: it must be
    /// unpredictable to an attacker without the key, and it is.
    seed: [u8; 32],
}

impl StreamCipher {
    /// The cipher for the file key `key`; `None` only where AES refuses the
    /// key, which it does not for 32 bytes.
    fn new(key: [u8; 32]) -> Option<StreamCipher> {
        let mut seed_input = Vec::with_capacity(40);
        seed_input.extend_from_slice(&key);
        seed_input.extend_from_slice(b"tpdf-iv");
        Some(StreamCipher {
            aes: Aes::new(&key)?,
            seed: tinker_pdf_crypto::sha2::sha256(&seed_input),
        })
    }

    fn iv_for(&self, num: u32, counter: u32) -> [u8; 16] {
        let mut input = Vec::with_capacity(40);
        input.extend_from_slice(&self.seed);
        input.extend_from_slice(&num.to_be_bytes());
        input.extend_from_slice(&counter.to_be_bytes());
        let digest = tinker_pdf_crypto::sha2::sha256(&input);
        let mut iv = [0u8; 16];
        iv.copy_from_slice(&digest[..16]);
        iv
    }

    fn seal_stream(&self, data: &[u8], num: u32) -> Vec<u8> {
        self.aes
            .cbc_encrypt_with_iv_prefix(&self.iv_for(num, 0), data)
    }
}

/// What a writer needs of an encryption scheme, whichever one it is.
///
/// Two implement it and they exist for opposite reasons. [`FreshCipher`] is the
/// one a full save makes: a *fresh* R6 key, which is the only scheme this engine
/// writes when it gets to choose, or an older revision's where the caller chose
/// that ([`LegacyEncryption`]). [`InheritedCipher`] reproduces the
/// encryption of a file that already exists, because an incremental update
/// appends into one whose `/Encrypt` still stands and does not get to choose
/// at all — it must speak RC4 to an RC4 file (7.6.2).
///
/// What is sealed is so for the object that has it, which each is told as `at`:
/// 7.6.2 has an object's key be of its number and its generation.
pub trait ObjectCipher {
    /// Encrypts the data of the stream that `at` names.
    fn encrypt_stream(&self, data: &[u8], at: ObjRef) -> Vec<u8>;
    /// A copy of `object`, which `at` names, with every string inside it
    /// encrypted.
    fn encrypt_strings(&self, object: &Object, at: ObjRef) -> Object;
    /// Encrypts several streams, each `(data, at)`, giving each the bytes
    /// [`ObjectCipher::encrypt_stream`] gives it alone, in the order given;
    /// a cipher that seals them side by side through the AES core counts
    /// the passes it ran into `work` ([`crate::Stats::stream_seal_passes`]).
    /// An object at a time, counting nothing, unless the cipher says
    /// otherwise.
    fn encrypt_streams(&self, streams: &[(&[u8], ObjRef)], work: Option<&Work>) -> Vec<Vec<u8>> {
        let _ = work;
        streams
            .iter()
            .map(|&(data, at)| self.encrypt_stream(data, at))
            .collect()
    }
    /// What embedded file streams are encrypted with, where the file has them
    /// under a crypt filter of their own (7.6.5, Table 20's `/EFF`); `None`
    /// where they are encrypted as every other stream is.
    fn for_files(&self) -> Option<InheritedCipher<'_>> {
        None
    }
}

impl ObjectCipher for StreamCipher {
    fn encrypt_stream(&self, data: &[u8], at: ObjRef) -> Vec<u8> {
        self.seal_stream(data, at.num)
    }

    fn encrypt_strings(&self, object: &Object, at: ObjRef) -> Object {
        let mut counter = 1u32;
        walk_strings(object, &mut counter, &mut |bytes, nonce| {
            self.aes
                .cbc_encrypt_with_iv_prefix(&self.iv_for(at.num, nonce), bytes)
        })
    }

    /// Side by side: each stream a chain of its own under its own derived
    /// IV, through the one expanded key, a chain a lane
    /// ([`Aes::cbc_encrypt_side_by_side`]); a lone stream is a chain alone,
    /// the single-chain path's pass of one word a block.
    fn encrypt_streams(&self, streams: &[(&[u8], ObjRef)], work: Option<&Work>) -> Vec<Vec<u8>> {
        let chains: Vec<([u8; 16], &[u8])> = streams
            .iter()
            .map(|&(data, at)| (self.iv_for(at.num, 0), data))
            .collect();
        let sealed = self.aes.cbc_encrypt_side_by_side(&chains);
        if let Some(work) = work {
            work.add(Counter::StreamSealPasses, sealed.passes);
        }
        sealed.chains
    }
}

/// The cipher of a file that is encrypted afresh.
pub(crate) enum FreshCipher {
    /// AES-256 under the file key: revision 6, and the public-key handler at
    /// `/V 5`.
    Aes256(StreamCipher),
    /// An older revision's, under a key of its own for each object, which is
    /// what an update of a file of that revision seals with.
    Legacy(FileKey),
}

impl ObjectCipher for FreshCipher {
    fn encrypt_stream(&self, data: &[u8], at: ObjRef) -> Vec<u8> {
        match self {
            FreshCipher::Aes256(cipher) => cipher.encrypt_stream(data, at),
            FreshCipher::Legacy(key) => InheritedCipher { key }.encrypt_stream(data, at),
        }
    }

    fn encrypt_strings(&self, object: &Object, at: ObjRef) -> Object {
        match self {
            FreshCipher::Aes256(cipher) => cipher.encrypt_strings(object, at),
            FreshCipher::Legacy(key) => InheritedCipher { key }.encrypt_strings(object, at),
        }
    }

    fn encrypt_streams(&self, streams: &[(&[u8], ObjRef)], work: Option<&Work>) -> Vec<Vec<u8>> {
        match self {
            FreshCipher::Aes256(cipher) => cipher.encrypt_streams(streams, work),
            FreshCipher::Legacy(key) => InheritedCipher { key }.encrypt_streams(streams, work),
        }
    }
}

/// The encryption of the file an incremental update is appending to.
pub struct InheritedCipher<'a> {
    /// The key the document authenticated with, and the methods it names.
    pub key: &'a tinker_pdf_crypto::FileKey,
}

impl ObjectCipher for InheritedCipher<'_> {
    fn encrypt_stream(&self, data: &[u8], at: ObjRef) -> Vec<u8> {
        self.key.encrypt_stream(at.num, at.gen, data)
    }

    fn encrypt_strings(&self, object: &Object, at: ObjRef) -> Object {
        let mut counter = 1u32;
        walk_strings(object, &mut counter, &mut |bytes, nonce| {
            self.key.encrypt_string(at.num, at.gen, nonce, bytes)
        })
    }

    /// Side by side where the file's method is `/AESV3`, whose key is the
    /// file's own; an object at a time under RC4 and `/AESV2`, which key each
    /// object apart (`FileKey::encrypt_streams`).
    fn encrypt_streams(&self, streams: &[(&[u8], ObjRef)], work: Option<&Work>) -> Vec<Vec<u8>> {
        let streams = streams.iter().map(|&(data, at)| (at.num, at.gen, data));
        let streams: Vec<(u32, u16, &[u8])> = streams.collect();
        let sealed = self.key.encrypt_streams(&streams);
        if let Some(work) = work {
            work.add(Counter::StreamSealPasses, sealed.passes);
        }
        sealed.chains
    }

    fn for_files(&self) -> Option<InheritedCipher<'_>> {
        let is_apart = self.key.has_files_apart();
        is_apart.then(|| InheritedCipher {
            key: self.key.files(),
        })
    }
}

/// Rebuilds `object` with every string in it passed through `seal`.
///
/// Shared by both ciphers so the *traversal* cannot differ between them — only
/// the arithmetic does. `counter` distinguishes several strings inside one
/// object, which would otherwise share an initialisation vector.
fn walk_strings(
    object: &Object,
    counter: &mut u32,
    seal: &mut dyn FnMut(&[u8], u32) -> Vec<u8>,
) -> Object {
    match object {
        Object::String(s) => {
            let nonce = *counter;
            *counter = counter.saturating_add(1);
            // Hex, because ciphertext is arbitrary bytes and a literal string
            // would need every one of them escaped.
            Object::String(PdfString::hex(seal(&s.bytes, nonce)))
        }
        Object::Array(items) => Object::Array(
            items
                .iter()
                .map(|item| walk_strings(item, counter, seal))
                .collect(),
        ),
        Object::Dict(dict) => {
            let mut out = Dict::with_capacity(dict.len());
            for (key, value) in dict.iter() {
                out.insert(*key, walk_strings(value, counter, seal));
            }
            Object::Dict(out)
        }
        other => other.clone(),
    }
}

/// Which security handler a rewrite seals with: the standard one's password
/// ([`WriteOptions::encryption`]) or the public-key one's recipients
/// ([`crate::DocumentEditor::save_sealed`]). Crate-private, so that neither
/// public type had to change to carry the other.
#[derive(Clone, Copy)]
pub(crate) enum Sealing<'a> {
    /// 7.6.4's standard handler at R6.
    Password(&'a Encryption),
    /// The same handler at R2, R3 or R4.
    Legacy(&'a LegacyEncryption),
    /// 7.6.5's `/Adobe.PubSec`, its file key already sealed.
    PublicKey(&'a crate::pubsec::PublicKeyEncryption),
}

impl<'a> Sealing<'a> {
    /// The scheme `options` asks for on its own.
    pub(crate) fn from_options(options: &'a WriteOptions) -> Option<Sealing<'a>> {
        let legacy = options.legacy_encryption.as_ref().map(Sealing::Legacy);
        legacy.or_else(|| options.encryption.as_ref().map(Sealing::Password))
    }

    /// The caller's entropy the file identifier is mixed with, which is what
    /// keeps an encrypted file's `/ID` from confirming a guess at its
    /// plaintext (see [`with_identifier`]).
    pub(super) fn identifier_entropy(self) -> &'a [u8; 48] {
        match self {
            Sealing::Password(encryption) => &encryption.entropy,
            Sealing::Legacy(legacy) => legacy.entropy(),
            Sealing::PublicKey(sealed) => sealed.identifier_entropy(),
        }
    }
}

/// The `/Encrypt` dictionary and the cipher for either handler, in a file that
/// ends with `trailer`: before R5 the key is made of its `/ID` too.
pub(crate) fn build_sealing(
    sealing: Sealing<'_>,
    trailer: &Dict,
    names: &NameTable,
) -> Option<(Dict, FreshCipher)> {
    let (dict, cipher) = match sealing {
        Sealing::Password(encryption) => build_encryption(encryption, names)?,
        Sealing::PublicKey(sealed) => build_public_key(sealed, names)?,
        Sealing::Legacy(legacy) => return Some(build_legacy(legacy, trailer, names)),
    };
    Some((dict, FreshCipher::Aes256(cipher)))
}

/// 7.6.4's `/Encrypt` at the revision of `legacy`'s cipher, and the key.
fn build_legacy(
    legacy: &LegacyEncryption,
    trailer: &Dict,
    names: &NameTable,
) -> (Dict, FreshCipher) {
    let (version, revision, bits, method) = match legacy.cipher() {
        LegacyCipher::Rc4Of40Bits => (1, 2, 40, CryptMethod::Rc4),
        LegacyCipher::Rc4Of128Bits => (2, 3, 128, CryptMethod::Rc4),
        LegacyCipher::Aes128 => (4, 4, 128, CryptMethod::AesV2),
    };
    let identifier = trailer.get_array(Name::ID).and_then(<[Object]>::first);
    let identifier = identifier.and_then(Object::as_string);
    let params = HandlerParams {
        v: version,
        r: revision,
        length_bits: bits,
        p: legacy.permissions(),
        id_first: identifier.map(|id| id.bytes.clone()).unwrap_or_default(),
        encrypt_metadata: true,
        ..HandlerParams::default()
    };
    let built = handler::build_legacy(&params, legacy.user(), legacy.owner());

    let mut dict = Dict::new();
    dict.insert(Name::FILTER, Object::Name(names.intern(b"Standard")));
    dict.insert(names.intern(b"V"), Object::Int(version));
    dict.insert(names.intern(b"R"), Object::Int(revision));
    // Table 20: 40 bits is the default, and /V 1 has no other length to say.
    if version > 1 {
        dict.insert(names.intern(b"Length"), Object::Int(bits));
    }
    dict.insert(names.intern(b"P"), Object::Int(i64::from(params.p)));
    dict.insert(names.intern(b"O"), Object::String(PdfString::hex(built.o)));
    dict.insert(names.intern(b"U"), Object::String(PdfString::hex(built.u)));
    if version == 4 {
        dict.insert(names.intern(b"EncryptMetadata"), Object::Bool(true));
        insert_standard_filter(&mut dict, b"AESV2", 16, names);
    }
    // A writer has the owner's authority over what it writes.
    let outcome = AuthOutcome::Owner;
    let key = FileKey::from_derived(built.file_key, revision, method, method, outcome);
    (dict, FreshCipher::Legacy(key))
}

/// The one crypt filter of a password-encrypted file, for its streams and its
/// strings (7.6.5): `method`, under a key of `length` bytes.
///
/// From `/V 4` on a file names its crypt filters, and `/StmF` and `/StrF` say
/// which applies to streams and strings. Without them a reader falls back to
/// `/Identity` and reads ciphertext as content.
fn insert_standard_filter(dict: &mut Dict, method: &[u8], length: i64, names: &NameTable) {
    let mut std_cf = Dict::new();
    std_cf.insert(names.intern(b"CFM"), Object::Name(names.intern(method)));
    std_cf.insert(
        names.intern(b"AuthEvent"),
        Object::Name(names.intern(b"DocOpen")),
    );
    std_cf.insert(names.intern(b"Length"), Object::Int(length));
    let mut cf = Dict::new();
    cf.insert(names.intern(b"StdCF"), Object::Dict(std_cf));
    dict.insert(names.intern(b"CF"), Object::Dict(cf));
    dict.insert(names.intern(b"StmF"), Object::Name(names.intern(b"StdCF")));
    dict.insert(names.intern(b"StrF"), Object::Name(names.intern(b"StdCF")));
}

/// 7.6.5's `/Encrypt` for a public-key handler at AES-256: `/Filter
/// /Adobe.PubSec`, `/SubFilter /adbe.pkcs7.s5` (crypt filters carry the
/// recipients), `/V 5`, and one crypt filter — `/AESV3`, its `/Recipients`
/// the sealed envelopes in the order the key was derived over.
///
/// From the file key on, everything is the standard handler's R6: AESV3
/// takes the file key as it is, so the cipher is the same [`StreamCipher`]
/// a password-encrypted rewrite uses, and only this dictionary differs.
fn build_public_key(
    sealed: &crate::pubsec::PublicKeyEncryption,
    names: &NameTable,
) -> Option<(Dict, StreamCipher)> {
    let filter_name = names.intern(b"DefaultCryptFilter");
    let mut filter = Dict::new();
    filter.insert(Name::TYPE, Object::Name(names.intern(b"CryptFilter")));
    filter.insert(names.intern(b"CFM"), Object::Name(names.intern(b"AESV3")));
    filter.insert(
        names.intern(b"AuthEvent"),
        Object::Name(names.intern(b"DocOpen")),
    );
    // ISO 32000-1 Table 25: the standard handler gives a crypt filter's
    // `/Length` in bytes, "public-key security handlers express it as is" —
    // in bits. So a public-key AESV3 filter says 256 where `build_encryption`
    // says 32. This tree's reader takes the key length from `/V` and ignores
    // the filter's, so nothing here would notice either; another reader might.
    filter.insert(names.intern(b"Length"), Object::Int(256));
    filter.insert(
        names.intern(b"Recipients"),
        Object::Array(
            sealed
                .recipients()
                .iter()
                .map(|envelope| Object::String(PdfString::hex(envelope.clone())))
                .collect(),
        ),
    );
    // No `/EncryptMetadata`: Table 27 puts the public-key handler's in the
    // crypt filter and Table 21 the standard one's on `/Encrypt`, and a reader
    // may look in either for both. The one value they all agree on is the
    // default both places share — true, which is what this writer does.
    let mut cf = Dict::new();
    cf.insert(filter_name, Object::Dict(filter));

    let mut dict = Dict::new();
    dict.insert(Name::FILTER, Object::Name(names.intern(b"Adobe.PubSec")));
    dict.insert(
        names.intern(b"SubFilter"),
        Object::Name(names.intern(b"adbe.pkcs7.s5")),
    );
    dict.insert(names.intern(b"V"), Object::Int(5));
    dict.insert(names.intern(b"Length"), Object::Int(256));
    dict.insert(
        names.intern(b"P"),
        Object::Int(i64::from(sealed.permissions())),
    );
    dict.insert(names.intern(b"CF"), Object::Dict(cf));
    dict.insert(names.intern(b"StmF"), Object::Name(filter_name));
    dict.insert(names.intern(b"StrF"), Object::Name(filter_name));
    Some((dict, StreamCipher::new(sealed.file_key())?))
}

/// Builds the `/Encrypt` dictionary and the cipher that goes with it.
pub(crate) fn build_encryption(
    encryption: &Encryption,
    names: &NameTable,
) -> Option<(Dict, StreamCipher)> {
    // Algorithm 2.A tries the owner password first and every reader tries
    // the empty one first, so a `/O` derived from "" would hand the owner's
    // authority, and the file key, to anybody whatever the user password
    // was. Algorithm 3 step (a)'s rule for R2 to R4 — "if there is no owner
    // password, use the user password instead" — is taken for R6 as well.
    let owner = match encryption.owner_password.is_empty() {
        true => &encryption.user_password,
        false => &encryption.owner_password,
    };
    let built = tinker_pdf_crypto::handler::build_r6(
        encryption.user_password.as_bytes(),
        owner.as_bytes(),
        encryption.permissions,
        true,
        &encryption.entropy,
    )?;

    let mut dict = Dict::new();
    dict.insert(Name::FILTER, Object::Name(names.intern(b"Standard")));
    dict.insert(names.intern(b"V"), Object::Int(5));
    dict.insert(names.intern(b"R"), Object::Int(6));
    dict.insert(names.intern(b"Length"), Object::Int(256));
    dict.insert(
        names.intern(b"P"),
        Object::Int(i64::from(encryption.permissions)),
    );
    dict.insert(names.intern(b"U"), Object::String(PdfString::hex(built.u)));
    dict.insert(
        names.intern(b"UE"),
        Object::String(PdfString::hex(built.ue)),
    );
    dict.insert(names.intern(b"O"), Object::String(PdfString::hex(built.o)));
    dict.insert(
        names.intern(b"OE"),
        Object::String(PdfString::hex(built.oe)),
    );
    dict.insert(
        names.intern(b"Perms"),
        Object::String(PdfString::hex(built.perms)),
    );
    dict.insert(names.intern(b"EncryptMetadata"), Object::Bool(true));

    insert_standard_filter(&mut dict, b"AESV3", 32, names);

    Some((dict, StreamCipher::new(built.file_key)?))
}
