//! The version of PDF that a rewrite declares: the one it is asked for, and no earlier one than
//! the document says it is of, by its header (7.5.2) or by its catalog where that says a later
//! (7.7.2). What a version brought is in the file still, and its text strings are encoded for it.

use std::sync::Arc;

use tinker_pdf_cos::write::{Encryption, StreamCoding, WriteMode, WriteOptions};
use tinker_pdf_cos::{CosDocument, Dict, DocumentEditor, Name};

mod written_support;
use written_support::{rewritten, Key, Locked};

/// A file of one empty page whose header says `header`, and whose catalog `version` where that
/// is something. The catalog is in the trailer itself where `is_direct`, as 7.5.5 has it nowhere.
fn document(header: &str, version: Option<&str>, is_direct: bool) -> Vec<u8> {
    let version = version.map(|version| format!(" /Version /{version}"));
    let catalog = format!(
        "<< /Type /Catalog /Pages 2 0 R{} >>",
        version.unwrap_or_default()
    );
    let named = if is_direct { "(none)" } else { &catalog };
    let objects = [
        named,
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R /Resources << >> >>",
        "<< /Length 13 >>\nstream\n0 0 9 9 re f \nendstream",
    ];
    let mut out = format!("%PDF-{header}\n%\u{e2}\u{e3}\u{cf}\u{d3}\n")
        .chars()
        .map(|c| c as u8)
        .collect::<Vec<u8>>();
    let mut table = String::from("xref\n0 5\n0000000000 65535 f \n");
    for (num, object) in (1..).zip(objects) {
        table += &format!("{:010} 00000 n \n", out.len());
        out.extend_from_slice(format!("{num} 0 obj\n{object}\nendobj\n").as_bytes());
    }
    let at = out.len();
    let root = if is_direct { &catalog } else { "1 0 R" };
    let id = "<00112233445566778899AABBCCDDEEFF>";
    table +=
        &format!("trailer\n<< /Size 5 /Root {root} /ID [{id} {id}] >>\nstartxref\n{at}\n%%EOF\n");
    out.extend_from_slice(table.as_bytes());
    out
}

/// What a file says it is of: its header's version, and its catalog's, wherever that is.
fn stated(doc: &CosDocument) -> (String, Option<String>) {
    let own = || doc.catalog().map(|catalog| Dict::clone(&catalog));
    let catalog = doc.trailer().get_dict(Name::ROOT).cloned().or_else(own);
    let catalog = catalog.expect("a catalog");
    let version = doc.resolve_key(&catalog, doc.intern(b"Version"));
    let version = version.as_name().and_then(|name| doc.name_bytes(name));
    (
        doc.header_version().expect("a header"),
        version.map(|version| String::from_utf8_lossy(&version).into_owned()),
    )
}

/// Every layout a rewrite has, by what it is.
fn layouts() -> Vec<(&'static str, WriteOptions)> {
    let usual = WriteOptions::default;
    vec![
        ("plain", usual()),
        (
            "object streams",
            WriteOptions {
                object_streams: true,
                compress: true,
                ..usual()
            },
        ),
        (
            "linearized",
            WriteOptions {
                linearize: true,
                ..usual()
            },
        ),
        (
            "encrypted",
            WriteOptions {
                encryption: Some(Encryption {
                    user_password: "user".to_string(),
                    owner_password: "owner".to_string(),
                    permissions: -4,
                    entropy: [3; 48],
                }),
                ..usual()
            },
        ),
        ("normalised", WriteOptions::normalised()),
    ]
}

/// `input` saved by `options`, held valid.
fn saved(what: &str, input: &[u8], options: &WriteOptions) -> CosDocument {
    let doc = CosDocument::open(input.to_vec()).expect("it opens");
    let bytes = DocumentEditor::new(Arc::new(doc)).save(options);
    match &options.encryption {
        Some(encryption) => {
            let key = Key::Password(&encryption.user_password);
            rewritten(what, input, Locked { bytes, key })
        }
        None => rewritten(what, input, bytes),
    }
}

/// **A document is never written as one of an earlier version than it says**, in any layout: a
/// header that says a later one stays, and so does a catalog that does, which the header says
/// then too; and a catalog that said an earlier one than its header says the header's. What a
/// caller asks for wins where it is later, and a document that is of no later one has the file
/// that it had, its catalog as it came.
#[test]
fn a_rewrite_declares_no_earlier_version_than_the_document() {
    for (header, catalog, asked, written) in [
        ("2.0", None, (1, 7), ("2.0", None)),
        ("1.4", Some("2.0"), (1, 7), ("2.0", Some("2.0"))),
        ("2.0", Some("1.6"), (1, 7), ("2.0", Some("2.0"))),
        ("1.7", None, (1, 4), ("1.7", None)),
        ("1.3", Some("1.6"), (1, 5), ("1.6", Some("1.6"))),
        ("1.7", Some("banana"), (1, 4), ("1.7", Some("banana"))),
        // Of none that is later than what was asked for.
        ("1.4", None, (1, 7), ("1.7", None)),
        ("1.4", Some("1.6"), (1, 7), ("1.7", Some("1.6"))),
        ("1.7", Some("1.4"), (1, 7), ("1.7", Some("1.4"))),
        ("1.7", Some("1.4"), (2, 0), ("2.0", Some("1.4"))),
        ("2.0", None, (2, 0), ("2.0", None)),
    ] {
        let input = document(header, catalog, false);
        for (layout, options) in layouts() {
            let what = format!("{header}, {catalog:?}, asked for {asked:?}, {layout}");
            let options = WriteOptions {
                version: asked,
                ..options
            };
            let (is_of, says) = stated(&saved(&what, &input, &options));
            assert_eq!((is_of.as_str(), says.as_deref()), written, "{what}");
        }
    }
}

/// A coding that extends PDF 2.0 (7.12.3) raises what is left to raise, and an update, which
/// follows the header that is there, leaves both as they are.
#[test]
fn an_extension_raises_the_version_and_an_update_does_not() {
    for (header, catalog, says) in [
        ("1.4", Some("1.6"), Some("2.0")),
        ("2.0", Some("1.6"), Some("2.0")),
        ("1.4", None, None),
    ] {
        let what = format!("{header}, {catalog:?}");
        let input = document(header, catalog, false);
        let mut long = input.clone();
        // A stream that a coding makes shorter.
        let short = b"<< /Length 13 >>\nstream\n0 0 9 9 re f \nendstream";
        let at = long.windows(short.len()).position(|w| w == short);
        let at = at.expect("the stream");
        let content = "0 0 9 9 re f ".repeat(200);
        let stream = format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        );
        long.splice(at..at + short.len(), stream.bytes());
        let coded = WriteOptions {
            compress: true,
            coding: StreamCoding::Brotli(tinker_pdf_filters::BrotliLevel::Ratio),
            ..WriteOptions::default()
        };
        let doc = CosDocument::open(long.clone()).expect("it opens");
        let bytes = DocumentEditor::new(Arc::new(doc)).save(&coded);
        let written = CosDocument::open(bytes).expect("it opens");
        let (is_of, says_now) = stated(&written);
        assert_eq!(
            (is_of.as_str(), says_now.as_deref()),
            ("2.0", says),
            "{what}"
        );

        let update = WriteOptions {
            mode: WriteMode::Incremental,
            version: (2, 0),
            ..WriteOptions::default()
        };
        let updated = stated(&saved(&what, &input, &update));
        assert_eq!(
            (updated.0.as_str(), updated.1.as_deref()),
            (header, catalog),
            "{what}"
        );
    }
}

/// A document whose catalog is in its trailer, where 7.5.5 has a reference, is raised there.
#[test]
fn a_catalog_in_the_trailer_is_raised_where_it_is() {
    let input = document("2.0", Some("1.4"), true);
    let written = saved("a catalog in the trailer", &input, &WriteOptions::default());
    assert_eq!(
        stated(&written),
        ("2.0".to_string(), Some("2.0".to_string()))
    );
}
