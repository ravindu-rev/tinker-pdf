//! The documents the tree commits, for the tests that save every one of them:
//! the PDFs of `testdata/`, and the books and fixed documents this engine
//! converts, each as the PDF it wrote of them.
//!
//! What a test saves of one it opens through [`Source::written`], which holds
//! it to the validate-on-save helper, so a test that has this module has
//! `written_support` beside it.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use tinker_pdf::{Document, ObjRef, Object, RenderOptions};
use tinker_pdf_cos::write::write_object;
use tinker_pdf_cos::{Dict, Name};

use crate::written_support::{authored, expecting, rewritten, Expected, Handed, Key, Locked};

/// Where the committed documents that this build opens are, and the extensions they have
/// there.
const COMMITTED: &[(&str, &[&str])] = &[
    ("testdata", &["pdf"]),
    #[cfg(feature = "epub")]
    ("crates/tinker-pdf/tests/epub", &["epub"]),
    #[cfg(feature = "xps")]
    ("crates/tinker-pdf/tests/xps", &["xps", "oxps"]),
];

/// The user passwords `testdata/README.md` gives its two encrypted files.
fn password(name: &str) -> Option<&'static str> {
    match name {
        "testdata/encrypted-aes256.pdf" => Some("open-sesame"),
        "testdata/permissions-noprint.pdf" => Some("user"),
        _ => None,
    }
}

/// The repository's root.
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The name of every committed document that this build opens, in order: its path from the
/// root.
pub fn committed() -> Vec<String> {
    let mut names = Vec::new();
    for (directory, extensions) in COMMITTED {
        let entries = std::fs::read_dir(root().join(directory)).expect("a committed directory");
        let before = names.len();
        for entry in entries {
            let path = entry.expect("an entry").path();
            let extension = path.extension().and_then(|e| e.to_str()).unwrap_or("");
            if extensions.contains(&extension) {
                let file = path.file_name().and_then(|n| n.to_str()).expect("a name");
                names.push(format!("{directory}/{file}"));
            }
        }
        names[before..].sort();
        assert!(names.len() > before, "{directory} holds its documents");
    }
    names
}

/// A document a test saves, as a PDF: a file's own bytes, or the PDF this
/// engine converts it to.
pub struct Source {
    pub name: String,
    /// The PDF's bytes.
    pub bytes: Vec<u8>,
    /// Whether this engine converted it from something else.
    pub converted: bool,
    /// What opens it, where it is locked.
    pub password: Option<&'static str>,
    /// It, open and authenticated.
    pub doc: Document,
    /// What each of its pages shows.
    pub pages: Vec<(Vec<u8>, String)>,
    /// What is wrong with it on purpose, where that stays wrong in every save of it.
    pub damage: Vec<Expected>,
}

impl Source {
    /// The committed document `name`.
    pub fn open(name: &str) -> Source {
        let bytes = std::fs::read(root().join(name)).expect("a committed document");
        Source::of(name, bytes)
    }

    /// The document `bytes` hold.
    pub fn of(name: &str, bytes: Vec<u8>) -> Source {
        let read = Document::open(bytes.clone()).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let converted = read.archive().is_some();
        let (bytes, doc) = if converted {
            let written = read.cos().bytes().to_vec();
            let doc = Document::open(written.clone()).expect("the PDF it was converted to");
            (written, doc)
        } else {
            (bytes, read)
        };
        let password = password(name);
        if let Some(password) = password {
            doc.authenticate(password).expect("the password it lists");
        }
        Source {
            name: name.to_string(),
            bytes,
            converted,
            password,
            pages: shown(&doc),
            doc,
            damage: Vec::new(),
        }
    }

    /// The document as `bytes` have it, which a save that was `how` wrote of
    /// it, under `password` where that sealed them.
    pub fn rewritten(&self, how: &str, bytes: Vec<u8>, password: Option<&'static str>) -> Source {
        let doc = Document::open(bytes.clone()).expect("it opens");
        if let Some(password) = password {
            doc.authenticate(password).expect("its password");
        }
        Source {
            name: format!("{} {how}", self.name),
            bytes,
            converted: self.converted,
            password,
            pages: shown(&doc),
            doc,
            damage: self.damage.clone(),
        }
    }

    /// The file, with what opens it where it is locked.
    fn locked(&self) -> Handed<'static> {
        match self.password {
            Some(password) => Locked {
                bytes: self.bytes.clone(),
                key: Key::Password(password),
            }
            .into(),
            None => self.bytes.clone().into(),
        }
    }

    /// What a save wrote of it, held strictly valid: as a document this engine
    /// wrote where it converted it, and otherwise as a rewrite of the file; or
    /// where the file is damaged on purpose, held to that damage and no more.
    #[track_caller]
    pub fn written<'k>(&self, label: &str, output: impl Into<Handed<'k>>) -> Document {
        if !self.damage.is_empty() {
            expecting(label, output, &self.damage)
        } else if self.converted {
            authored(label, output)
        } else {
            rewritten(label, self.locked(), output)
        }
    }
}

/// A stream of a document: its filters, its `/Type`, and its bytes as they
/// are stored.
pub struct Stored {
    pub filters: Vec<String>,
    pub kind: Option<String>,
    pub raw: Vec<u8>,
    /// How many bytes they take with its dictionary, as this engine spells
    /// one, but for its `/Length`.
    pub len: usize,
}

/// Every stream of `doc`, by object number.
pub fn streams(doc: &Document) -> BTreeMap<u32, Stored> {
    let cos = doc.cos();
    let named = |object: &Object| -> Option<String> {
        let name = cos.name_bytes(cos.resolve(object).as_name()?)?;
        Some(String::from_utf8_lossy(&name).into_owned())
    };
    let mut out = BTreeMap::new();
    for (num, _) in cos.xref().iter() {
        let at = ObjRef::new(num, 0);
        let Ok(object) = cos.get(at) else { continue };
        let Some(stream) = object.as_stream() else {
            continue;
        };
        let filter = cos.resolve_key(&stream.dict, cos.intern(b"Filter"));
        let filters = match filter.as_ref() {
            Object::Array(chain) => chain.iter().filter_map(named).collect(),
            one => named(one).into_iter().collect(),
        };
        let mut dict = Dict::new();
        for (key, value) in stream.dict.iter().filter(|(key, _)| *key != Name::LENGTH) {
            dict.insert(*key, value.clone());
        }
        let mut spelled = Vec::new();
        write_object(&mut spelled, &Object::Dict(dict), cos.names_table());
        let raw = cos.stream_raw(at).expect("a stream's bytes");
        out.insert(
            num,
            Stored {
                filters,
                kind: named(&cos.resolve_key(&stream.dict, cos.intern(b"Type"))),
                len: spelled.len() + raw.len(),
                raw,
            },
        );
    }
    out
}

/// What each page shows: its pixels at half its size, and its text.
pub fn shown(doc: &Document) -> Vec<(Vec<u8>, String)> {
    shown_at(doc, 36.0)
}

/// What each page shows at `dpi` pixels an inch: them, and its text.
pub fn shown_at(doc: &Document, dpi: f64) -> Vec<(Vec<u8>, String)> {
    (0..doc.page_count())
        .map(|page| {
            let page = doc.page(page).expect("a page");
            let bitmap = page.render(&RenderOptions::at_dpi(dpi));
            (bitmap.data, page.text().plain_text())
        })
        .collect()
}
