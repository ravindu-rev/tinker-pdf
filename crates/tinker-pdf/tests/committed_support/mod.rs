//! The documents the tree commits, for the tests that save every one of them:
//! the PDFs of `testdata/`, and the books and fixed documents this engine
//! converts, each as the PDF it wrote of them.
//!
//! What a test saves of one it opens through [`Source::written`], which holds
//! it to the validate-on-save helper, so a test that has this module has
//! `written_support` beside it.

#![allow(dead_code)]

use std::path::{Path, PathBuf};

use tinker_pdf::{Document, RenderOptions};

use crate::written_support::{authored, rewritten, Handed, Key, Locked};

/// Where the committed documents are, and the extensions they have there.
const COMMITTED: [(&str, &[&str]); 3] = [
    ("testdata", &["pdf"]),
    ("crates/tinker-pdf/tests/epub", &["epub"]),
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

/// Every committed document's name, in order: its path from the root.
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
    /// Whether this engine wrote it.
    pub converted: bool,
    /// It, open and authenticated.
    pub doc: Document,
    /// What each of its pages shows.
    pub pages: Vec<(Vec<u8>, String)>,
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
        if let Some(password) = password(name) {
            doc.authenticate(password).expect("the password it lists");
        }
        Source {
            name: name.to_string(),
            bytes,
            converted,
            pages: shown(&doc),
            doc,
        }
    }

    /// The file, with what opens it where it is locked.
    fn locked(&self) -> Handed<'static> {
        match password(&self.name) {
            Some(password) => Locked {
                bytes: self.bytes.clone(),
                key: Key::Password(password),
            }
            .into(),
            None => self.bytes.clone().into(),
        }
    }

    /// What a save wrote of it, held strictly valid: as a document this engine
    /// wrote where it converted it, and otherwise as a rewrite of the file.
    #[track_caller]
    pub fn written<'k>(&self, label: &str, output: impl Into<Handed<'k>>) -> Document {
        if self.converted {
            authored(label, output)
        } else {
            rewritten(label, self.locked(), output)
        }
    }
}

/// What each page shows: its pixels, and its text.
pub fn shown(doc: &Document) -> Vec<(Vec<u8>, String)> {
    (0..doc.page_count())
        .map(|page| {
            let page = doc.page(page).expect("a page");
            let bitmap = page.render(&RenderOptions::at_dpi(36.0));
            (bitmap.data, page.text().plain_text())
        })
        .collect()
}
