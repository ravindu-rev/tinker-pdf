//! The word-box formats' published schemas, fetched rather than committed,
//! and the first-party validator that reads them (ROADMAP row FT-24,
//! `docs/design/word-boxes.md`).
//!
//! `tests/word-box-schemas/fetch.sh` fetches ALTO 4.4's schema, the XLink
//! schema it imports and PAGE XML 2019-07-15's schema into `target/`, and a
//! test reads `TINKER_WORD_BOX_SCHEMAS` — the **absolute** path of that
//! directory — checks each file's SHA-256 against the one recorded here and
//! in THIRDPARTY.md, and loads them into [`xsd::Schema`]. A test that cannot
//! read them prints [`SKIPPED`] and passes, which reads exactly like a pass,
//! so it prints [`RAN`] when it did read them, and
//! `TINKER_WORD_BOX_SCHEMAS_REQUIRED=1` makes a skip a failure.
//!
//! A test reaches it with `mod word_box_support;`.

#![allow(dead_code)]

pub mod xsd;

use std::path::PathBuf;

use xsd::Schema;

/// Printed when the fetched schemas were read. A local run greps for it.
pub const RAN: &str = "word-box-schemas: RAN";

/// Printed when they could not be.
pub const SKIPPED: &str = "word-box-schemas: SKIPPED";

/// ALTO v4's namespace.
pub const ALTO_NAMESPACE: &str = "http://www.loc.gov/standards/alto/ns-v4#";

/// PAGE XML 2019-07-15's namespace.
pub const PAGE_NAMESPACE: &str = "http://schema.primaresearch.org/PAGE/gts/pagecontent/2019-07-15";

/// XLink's namespace, which ALTO's schema imports.
pub const XLINK_NAMESPACE: &str = "http://www.w3.org/1999/xlink";

/// One fetched schema: its file name in the directory and its SHA-256.
pub struct Fetched {
    pub file: &'static str,
    pub sha256: &'static str,
}

/// ALTO 4.4's schema, from <https://www.loc.gov/standards/alto/v4/alto-4-4.xsd>.
pub const ALTO: Fetched = Fetched {
    file: "alto-4-4.xsd",
    sha256: "5564fd29d2dd090d8102b8a0aa081906afd677cd5ecc632312e56f21ea14702b",
};

/// The XLink schema ALTO imports, from
/// <http://www.loc.gov/standards/xlink/xlink.xsd>.
pub const XLINK: Fetched = Fetched {
    file: "xlink.xsd",
    sha256: "f1f5bb6003165cdd8f6c1fcc32f8fd1f965e1681010f3b9806d9460bcffa8a3c",
};

/// PAGE XML's content schema, from
/// <https://www.primaresearch.org/schema/PAGE/gts/pagecontent/2019-07-15/pagecontent.xsd>.
pub const PAGE: Fetched = Fetched {
    file: "pagecontent.xsd",
    sha256: "5d7da5af5f5e06d3b9cd1e78b407ffca1862f78ad9823ed89c302fb6409932d5",
};

/// Whether a skip is a failure: `TINKER_WORD_BOX_SCHEMAS_REQUIRED` set and
/// not `0`.
pub fn required() -> bool {
    std::env::var_os("TINKER_WORD_BOX_SCHEMAS_REQUIRED").is_some_and(|value| value != "0")
}

/// The directory `TINKER_WORD_BOX_SCHEMAS` names, if it names one.
pub fn directory() -> Option<PathBuf> {
    let path = PathBuf::from(std::env::var_os("TINKER_WORD_BOX_SCHEMAS")?);
    assert!(
        path.is_absolute() || !required(),
        "TINKER_WORD_BOX_SCHEMAS is {path:?}, which is relative: a test binary \
         runs from its crate directory. Pass an absolute path."
    );
    Some(path)
}

/// The bytes of one fetched schema, held to its SHA-256, or `None` where the
/// directory does not hold it.
pub fn read(schema: &Fetched) -> Option<Vec<u8>> {
    let bytes = std::fs::read(directory()?.join(schema.file)).ok()?;
    let digest: String = tinker_pdf_crypto::sha2::sha256(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(
        digest, schema.sha256,
        "{} is not the pinned schema: a schema republished in place would \
         validate against another file",
        schema.file
    );
    Some(bytes)
}

/// The two published schemas, loaded.
pub struct Published {
    /// ALTO 4.4, the XLink schema loaded with it.
    pub alto: Schema,
    /// PAGE XML 2019-07-15.
    pub page: Schema,
}

/// The published schemas read into the validator, or `None` where they have
/// not been fetched. A fetched schema that does not load is a failure.
pub fn published() -> Option<Published> {
    let alto = read(&ALTO)?;
    let xlink = read(&XLINK)?;
    let page = read(&PAGE)?;
    let alto = Schema::load(&[&alto, &xlink])
        .unwrap_or_else(|error| panic!("ALTO 4.4's schema does not load: {error}"));
    let page = Schema::load(&[&page])
        .unwrap_or_else(|error| panic!("PAGE XML's schema does not load: {error}"));
    Some(Published { alto, page })
}
