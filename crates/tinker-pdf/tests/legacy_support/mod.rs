//! Documents encrypted as revisions 2, 3 and 4 of the standard security
//! handler encrypt them: Algorithms 1 to 5 of ISO 32000-1 7.6.2 and 7.6.3,
//! written from the clauses for these tests and sharing nothing with the engine
//! but the hash and the two ciphers, which are held to vectors of their own.
//!
//! It is one author's reading on both sides, so it finds a slip and not a
//! misunderstanding; the documents of the fetched corpora, which other programs
//! encrypted, are what the reader is held to for that.

// Each suite that has this module uses its own part of it.
#![allow(dead_code)]

use tinker_pdf_crypto::{aes, md5::md5, rc4::rc4};

/// 7.6.3.3 step (a)'s padding string.
const PADDING: [u8; 32] = [
    0x28, 0xBF, 0x4E, 0x5E, 0x4E, 0x75, 0x8A, 0x41, 0x64, 0x00, 0x4E, 0x56, 0xFF, 0xFA, 0x01, 0x08,
    0x2E, 0x2E, 0x00, 0xB6, 0xD0, 0x68, 0x3E, 0x80, 0x2F, 0x0C, 0xA9, 0xFE, 0x64, 0x53, 0x69, 0x7A,
];

/// The first element of `/ID`.
pub const ID: [u8; 16] = *b"0123456789abcdef";

pub const PAGE: &str = "An encrypted page";
pub const TITLE: &str = "An encrypted title";

/// How a document is encrypted: the passwords are bytes, since before
/// revision 5 they are.
#[derive(Clone, Debug)]
pub struct Legacy {
    pub revision: u8,
    pub key_bytes: usize,
    pub aes: bool,
    pub user: Vec<u8>,
    pub owner: Vec<u8>,
    pub permissions: i32,
}

impl Legacy {
    /// The four this engine reads: 40-bit RC4, 128-bit RC4, and revision 4's
    /// crypt filters with either cipher.
    pub fn all(user: &[u8], owner: &[u8]) -> Vec<Legacy> {
        [(2, 5, false), (3, 16, false), (4, 16, false), (4, 16, true)]
            .map(|(revision, key_bytes, aes)| Legacy {
                revision,
                key_bytes,
                aes,
                user: user.to_vec(),
                owner: owner.to_vec(),
                permissions: -3904,
            })
            .to_vec()
    }

    pub fn name(&self) -> String {
        let cipher = if self.aes { "AES" } else { "RC4" };
        format!("revision {}, {cipher}", self.revision)
    }

    /// Algorithm 3: `/O`.
    pub fn o_entry(&self) -> Vec<u8> {
        o_entry(self.revision, self.key_bytes, &self.user, &self.owner)
    }

    /// Algorithm 2: the file key.
    pub fn file_key(&self) -> Vec<u8> {
        file_key(
            self.revision,
            self.key_bytes,
            &self.user,
            &self.o_entry(),
            self.permissions,
            &ID,
        )
    }

    /// Algorithm 4 or 5: `/U`.
    pub fn u_entry(&self) -> Vec<u8> {
        u_entry(self.revision, &self.file_key(), &ID)
    }

    /// 7.6.2: one string or stream of the object numbered `object`.
    fn seal(&self, object: u32, plain: &[u8]) -> Vec<u8> {
        let key = object_key(&self.file_key(), object, self.aes);
        if self.aes {
            aes::cbc_encrypt_with_iv_prefix(&key, &[object as u8; 16], plain)
                .expect("sixteen bytes")
        } else {
            rc4(&key, plain)
        }
    }

    /// The `/Encrypt` dictionary's entries, but for `/Filter`.
    pub fn entries(&self) -> String {
        let version = match self.revision {
            2 => 1,
            3 => 2,
            _ => 4,
        };
        let filters = if self.revision == 4 {
            format!(
                " /CF << /StdCF << /Type /CryptFilter /CFM /{} /AuthEvent /DocOpen /Length 16 >> \
                 >> /StmF /StdCF /StrF /StdCF",
                if self.aes { "AESV2" } else { "V2" }
            )
        } else {
            String::new()
        };
        format!(
            "/V {version} /R {} /Length {} /P {} /O <{}> /U <{}>{filters}",
            self.revision,
            self.key_bytes * 8,
            self.permissions,
            hex(&self.o_entry()),
            hex(&self.u_entry()),
        )
    }

    /// A document of one page and a title, both encrypted.
    pub fn document(&self) -> Vec<u8> {
        self.document_of("Standard")
    }

    /// The same under another handler's name.
    pub fn document_of(&self, filter: &str) -> Vec<u8> {
        document(
            &format!("/Filter /{filter} {}", self.entries()),
            |object, plain| self.seal(object, plain),
        )
    }
}

/// Algorithm 2 step (a).
fn padded(password: &[u8]) -> [u8; 32] {
    let mut out = [0; 32];
    let joined = [password, &PADDING].concat();
    out.copy_from_slice(&joined[..32]);
    out
}

/// A pass of RC4, and from revision 3 on nineteen more with the key XORed with
/// each number from 1 to 19.
fn stirred(revision: u8, key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut out = rc4(key, data);
    if revision >= 3 {
        for pass in 1..=19u8 {
            let key: Vec<u8> = key.iter().map(|byte| byte ^ pass).collect();
            out = rc4(&key, &out);
        }
    }
    out
}

pub fn o_entry(revision: u8, key_bytes: usize, user: &[u8], owner: &[u8]) -> Vec<u8> {
    // Step (a): the user password where there is no owner password.
    let owner = if owner.is_empty() { user } else { owner };
    let mut digest = md5(&padded(owner));
    if revision >= 3 {
        for _ in 0..50 {
            digest = md5(&digest);
        }
    }
    stirred(revision, &digest[..key_bytes], &padded(user))
}

pub fn file_key(
    revision: u8,
    key_bytes: usize,
    user: &[u8],
    o: &[u8],
    permissions: i32,
    id: &[u8],
) -> Vec<u8> {
    let input = [
        &padded(user)[..],
        &o[..32],
        &(permissions as u32).to_le_bytes(),
        id,
    ]
    .concat();
    let mut digest = md5(&input);
    if revision >= 3 {
        for _ in 0..50 {
            digest = md5(&digest[..key_bytes]);
        }
    }
    digest[..key_bytes].to_vec()
}

pub fn u_entry(revision: u8, key: &[u8], id: &[u8]) -> Vec<u8> {
    if revision == 2 {
        return rc4(key, &PADDING);
    }
    let mut out = stirred(revision, key, &md5(&[&PADDING[..], id].concat()));
    // Sixteen bytes of anybody's choosing.
    out.resize(32, 0);
    out
}

/// Algorithm 1, for objects of generation 0.
pub fn object_key(file_key: &[u8], object: u32, aes: bool) -> Vec<u8> {
    let mut input = file_key.to_vec();
    input.extend(&object.to_le_bytes()[..3]);
    input.extend([0, 0]);
    if aes {
        input.extend([0x73, 0x41, 0x6C, 0x54]);
    }
    md5(&input)[..(file_key.len() + 5).min(16)].to_vec()
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A document of one page and a title, each put through `seal` with the number
/// of the object it is in, under the encryption dictionary `encrypt`.
pub fn document(encrypt: &str, seal: impl Fn(u32, &[u8]) -> Vec<u8>) -> Vec<u8> {
    let content = seal(
        4,
        format!("BT /F1 12 Tf 20 40 Td ({PAGE}) Tj ET").as_bytes(),
    );
    let mut stream = format!("<< /Length {} >>\nstream\n", content.len()).into_bytes();
    stream.extend_from_slice(&content);
    stream.extend_from_slice(b"\nendstream");
    let objects: [Vec<u8>; 7] = [
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 4 0 R \
          /Resources << /Font << /F1 5 0 R >> >> >>"
            .to_vec(),
        stream,
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        format!("<< /Title <{}> >>", hex(&seal(6, TITLE.as_bytes()))).into_bytes(),
        format!("<< {encrypt} >>").into_bytes(),
    ];
    let mut pdf = b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n".to_vec();
    let mut table = format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for (at, body) in objects.iter().enumerate() {
        table.push_str(&format!("{:010} 00000 n \n", pdf.len()));
        pdf.extend_from_slice(format!("{} 0 obj\n", at + 1).as_bytes());
        pdf.extend_from_slice(body);
        pdf.extend_from_slice(b"\nendobj\n");
    }
    let at = pdf.len();
    pdf.extend_from_slice(table.as_bytes());
    let id = hex(&ID);
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R /Info 6 0 R /Encrypt 7 0 R /ID [<{id}> <{id}>] >>\n\
             startxref\n{at}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    pdf
}
