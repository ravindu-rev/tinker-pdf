//! Developer extensions (7.12): the catalog's `/Extensions`, read and written.
//!
//! Feature documentation: `docs/features/document-model.md`.
//!
//! A document that uses something its version of the standard does not define
//! says so here: a dictionary of registered prefixes (Annex E), each naming
//! the version extended, the developer's number for the extension and, since
//! PDF 2.0, where it is documented and which revision of it is meant. A
//! prefix's value is one developer extensions dictionary, or from PDF 2.0 an
//! array of them.
//!
//! One reader, [`extensions`], and one writer, `declare`, which
//! [`DocumentEditor::declare_extension`] and
//! [`crate::DocumentBuilder::declare_extension`] both go through, so what one
//! writes the other reads whatever wrote the file.
//!
//! Sources: ISO 32000-1 7.12 and its Table 50; and for what PDF 2.0 added,
//! whose text is not readable here, the PDF Association's approved errata of
//! 7.12 (`pdf-issues`, `docs/32000-2-2020/clause07.md`, at `d9b2519`), which
//! quote Table 49's `/URL` and `/ExtensionRevision`, and its object model
//! (`arlington-pdf-model`, `tsv/latest`, at `0983c7d`), whose `Extensions`
//! table gives a prefix its array form from 2.0 and whose `ISO_DevExtensions`
//! table gives the entries ISO's own technical specifications ask for.

use std::collections::BTreeSet;

use crate::edit::DocumentEditor;
use crate::limits;
use crate::name::{Name, NameTable};
use crate::object::{Dict, ObjRef, Object};
use crate::resolve::Resolve;
use crate::text_string::{decode_text_string, encode_text_string};

/// One developer extension a document declares: an entry of a developer
/// extensions dictionary (ISO 32000-1 7.12.2 Table 50, ISO 32000-2 7.12.3
/// Table 49) under the prefix it is filed by.
///
/// The type [`extensions`] hands back and the writer takes, so a declaration
/// written and read again is an equality. Every field a file leaves out, or
/// states as something else, is `None`: nothing is defaulted.
///
/// A document that uses what a company added to PDF 1.7, and says so:
///
/// ```
/// # use tinker_pdf_cos::{CosDocument, DocumentBuilder};
/// use tinker_pdf_cos::{extensions, DeveloperExtension};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |_| {});
/// let third_level = DeveloperExtension::new("ADBE", (1, 7), 3);
/// assert!(builder.declare_extension(&third_level));
/// // It extends a version that this document is not of.
/// assert!(!builder.declare_extension(&DeveloperExtension::new("ACME", (2, 0), 1)));
///
/// let doc = CosDocument::open(builder.finish())?;
/// assert_eq!(extensions(&doc), [third_level]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct DeveloperExtension {
    /// The developer's registered prefix (Annex E): `ADBE`, `ESIC`, `ISO_`.
    pub prefix: String,
    /// `/BaseVersion`: the version of PDF the extension extends, `(2, 0)` for
    /// `/2.0`. The clause makes it two integers with a full stop between
    /// them; a name of any other shape is `None`.
    pub base_version: Option<(u8, u8)>,
    /// `/ExtensionLevel`: the developer's number for the extension, read
    /// against [`DeveloperExtension::base_version`].
    pub level: Option<i64>,
    /// `/URL` (PDF 2.0): where the extension is documented.
    pub url: Option<String>,
    /// `/ExtensionRevision` (PDF 2.0): which revision of it is meant, as text
    /// for a person — `:2023` for the ISO technical specifications, their
    /// year of publication.
    pub revision: Option<String>,
}

impl DeveloperExtension {
    /// The extension `prefix` calls `level`, over the version
    /// `base_version`, naming no document and no revision.
    #[must_use]
    pub fn new(prefix: &str, base_version: (u8, u8), level: i64) -> DeveloperExtension {
        DeveloperExtension {
            prefix: prefix.to_owned(),
            base_version: Some(base_version),
            level: Some(level),
            url: None,
            revision: None,
        }
    }

    /// ISO/TS 32005:2023, *PDF 1.7 and 2.0 structure namespace inclusion in
    /// ISO 32000-2*: the extension of PDF 2.0 a document declares when its
    /// structure tree carries the elements of another namespace, MathML's
    /// under a `/Formula` among them.
    ///
    /// [`crate::DocumentBuilder::finish`] declares it for a document one of
    /// whose elements is in [`crate::MATHML_NAMESPACE`].
    ///
    /// ISO's entries take one form, which the approved errata's example of
    /// ISO/TS 32007 and the object model's table of them show: the prefix
    /// `ISO_`, the specification's number for a level, its page in ISO's
    /// catalogue and the part of its designation after the number, which for
    /// this one are page 45878 and `:2023`.
    ///
    /// A formula whose parts are MathML's:
    ///
    /// ```
    /// # use tinker_pdf_cos::MATHML_NAMESPACE;
    /// # use tinker_pdf_cos::{extensions, CosDocument, DeveloperExtension, DocumentBuilder, Tag};
    /// let mut builder = DocumentBuilder::with_version(2, 0);
    /// let mathml = builder.add_namespace(MATHML_NAMESPACE).ok_or("no namespaces")?;
    /// builder.add_page(200.0, 100.0, |page| {
    ///     page.tagged(b"Formula", |page| {
    ///         page.tagged_with(&Tag::new(b"math").namespace(mathml), |page| {
    ///             page.raw(b"0 0 9 9 re f")
    ///         });
    ///     });
    /// });
    /// let doc = CosDocument::open(builder.finish())?;
    /// assert_eq!(extensions(&doc), [DeveloperExtension::namespace_inclusion()]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn namespace_inclusion() -> DeveloperExtension {
        DeveloperExtension::new("ISO_", (2, 0), 32_005)
            .with_revision(":2023")
            .with_url("https://www.iso.org/standard/45878.html")
    }

    /// The same, documented at `url` (`/URL`, a PDF 2.0 entry).
    ///
    /// Where to read about the extension, and which edition of that is meant:
    ///
    /// ```
    /// # use tinker_pdf_cos::DeveloperExtension;
    /// let of_2023 = DeveloperExtension::new("ACME", (2, 0), 7)
    ///     .with_url("https://example.org/pdf/seals")
    ///     .with_revision(":2023");
    /// assert_eq!(of_2023.url.as_deref(), Some("https://example.org/pdf/seals"));
    /// assert_eq!(of_2023.revision.as_deref(), Some(":2023"));
    /// ```
    #[must_use]
    pub fn with_url(mut self, url: &str) -> DeveloperExtension {
        self.url = Some(url.to_owned());
        self
    }

    /// The same, at the revision `revision` names (`/ExtensionRevision`, a
    /// PDF 2.0 entry).
    #[must_use]
    pub fn with_revision(mut self, revision: &str) -> DeveloperExtension {
        self.revision = Some(revision.to_owned());
        self
    }

    /// Whether this is the extension `other` is: the same prefix, version and
    /// level, which is what 7.12.4 makes a developer's number mean. A
    /// declaration naming the extension without its documentation is still a
    /// declaration of it.
    fn is(&self, other: &DeveloperExtension) -> bool {
        self.prefix == other.prefix
            && self.base_version == other.base_version
            && self.level == other.level
    }

    /// The developer extensions dictionary this writes, in a document
    /// declaring `version`; `None` where it states no version or no level,
    /// both of which the table requires.
    ///
    /// The entries are in the table's order, `/Type` first. `/Type` is
    /// optional in ISO 32000-1's table and required of ISO's own extensions
    /// of 2.0, so it is written for an extension of 2.0 or later and left out
    /// for one of an earlier version, whose published examples carry none.
    /// `/URL` and `/ExtensionRevision` are PDF 2.0's and are not written
    /// below it.
    fn dictionary(&self, version: (u8, u8), names: &NameTable) -> Option<Dict> {
        let base = self.base_version?;
        let level = self.level?;
        let mut dict = Dict::new();
        if base >= (2, 0) {
            dict.insert(
                Name::TYPE,
                Object::Name(names.intern(b"DeveloperExtensions")),
            );
        }
        dict.insert(
            names.intern(b"BaseVersion"),
            Object::Name(names.intern(format!("{}.{}", base.0, base.1).as_bytes())),
        );
        dict.insert(names.intern(b"ExtensionLevel"), Object::Int(level));
        if version >= (2, 0) {
            for (key, value) in [
                (&b"ExtensionRevision"[..], &self.revision),
                (b"URL", &self.url),
            ] {
                if let Some(text) = value {
                    dict.insert(
                        names.intern(key),
                        Object::String(encode_text_string(text, version)),
                    );
                }
            }
        }
        Some(dict)
    }
}

/// Every developer extension the document declares: the catalog's
/// `/Extensions` (7.12), in the file's order, a prefix's array in the array's.
///
/// 7.12.1 makes the whole of it direct objects, nested in the catalog. A
/// dictionary or array written indirectly is followed all the same, each once
/// however often it is named, and the entries inside a developer extensions
/// dictionary are read where they stand: one that is a reference is not the
/// entry the clause defines and reads as absent. So a listing copies no byte
/// of the file twice, whatever refers to what.
///
/// An entry that is neither a dictionary nor an array of them declares
/// nothing and is not listed. Empty when the document declares none.
#[must_use]
pub fn extensions<R: Resolve + ?Sized>(doc: &R) -> Vec<DeveloperExtension> {
    let Some(catalog) = doc.catalog() else {
        return Vec::new();
    };
    let held = doc.resolve_key(&catalog, doc.intern(b"Extensions"));
    let Some(prefixes) = held.as_dict() else {
        return Vec::new();
    };
    listed(prefixes, &|object| doc.resolve(object), &|name| {
        doc.name_bytes(name)
    })
}

/// The extensions an `/Extensions` dictionary lists, `resolve` following a
/// reference and `spelled` giving a name its bytes.
fn listed(
    prefixes: &Dict,
    resolve: &dyn Fn(&Object) -> std::sync::Arc<Object>,
    spelled: &dyn Fn(Name) -> Option<std::sync::Arc<[u8]>>,
) -> Vec<DeveloperExtension> {
    let mut out = Vec::new();
    let mut followed: BTreeSet<ObjRef> = BTreeSet::new();
    for (key, value) in prefixes.iter() {
        if *key == Name::TYPE {
            continue;
        }
        let Some(prefix) = spelled(*key) else {
            continue;
        };
        let prefix = String::from_utf8_lossy(&prefix).into_owned();
        if !first_mention(value, &mut followed) {
            continue;
        }
        let value = resolve(value);
        match &*value {
            Object::Array(entries) => {
                for entry in entries.iter().take(limits::MAX_ARRAY_LEN) {
                    if !first_mention(entry, &mut followed) {
                        continue;
                    }
                    if let Object::Dict(dict) = &*resolve(entry) {
                        out.push(read(&prefix, dict, spelled));
                    }
                }
            }
            Object::Dict(dict) => out.push(read(&prefix, dict, spelled)),
            _ => {}
        }
    }
    out
}

/// Whether `object` is met for the first time: true for a direct object, and
/// for a reference not followed before.
fn first_mention(object: &Object, followed: &mut BTreeSet<ObjRef>) -> bool {
    object.as_objref().is_none_or(|r| followed.insert(r))
}

/// One developer extensions dictionary, filed under `prefix`.
fn read(
    prefix: &str,
    dict: &Dict,
    spelled: &dyn Fn(Name) -> Option<std::sync::Arc<[u8]>>,
) -> DeveloperExtension {
    let mut out = DeveloperExtension {
        prefix: prefix.to_owned(),
        base_version: None,
        level: None,
        url: None,
        revision: None,
    };
    for (key, value) in dict.iter() {
        let Some(key) = spelled(*key) else {
            continue;
        };
        let text = || {
            value
                .as_string()
                .map(|string| decode_text_string(&string.bytes))
        };
        match &*key {
            b"BaseVersion" => {
                out.base_version = value.as_name().and_then(spelled).and_then(|v| version(&v));
            }
            b"ExtensionLevel" => out.level = value.as_int(),
            b"URL" => out.url = text(),
            b"ExtensionRevision" => out.revision = text(),
            _ => {}
        }
    }
    out
}

/// 7.12.3 NOTE 1: a version's name is *"two integers with a PERIOD (2Eh)
/// between them"*, not a real number.
fn version(name: &[u8]) -> Option<(u8, u8)> {
    let (major, minor) = std::str::from_utf8(name).ok()?.split_once('.')?;
    let part = |text: &str| {
        text.bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| text.parse::<u8>().ok())
            .flatten()
    };
    Some((part(major)?, part(minor)?))
}

/// Adds `extension` to an `/Extensions` dictionary of a document declaring
/// `version`, and says whether the dictionary declares it afterwards.
///
/// - Already declared: nothing changes.
/// - Its prefix free: written as the prefix's one dictionary.
/// - Its prefix taken by another extension: from PDF 2.0 the prefix's value
///   becomes an array of every extension it held and this one, each a direct
///   dictionary; below 2.0 a prefix has one dictionary, so the one standing
///   stays and this is not declared.
///
/// Also not declared, changing nothing: an extension with no base version or
/// level, one whose base version is later than the document's (7.12.3 holds
/// it to *"less than or equal to the PDF version"*), and one whose prefix is
/// empty or is `Type`, the dictionary's own key.
pub(crate) fn declare(
    prefixes: &mut Dict,
    extension: &DeveloperExtension,
    version: (u8, u8),
    names: &NameTable,
    resolve: &dyn Fn(&Object) -> std::sync::Arc<Object>,
) -> bool {
    let Some(entry) = extension.dictionary(version, names) else {
        return false;
    };
    if extension.prefix.is_empty()
        || extension.prefix == "Type"
        || extension.base_version.is_none_or(|base| base > version)
    {
        return false;
    }
    let spelled = |name| names.bytes(name);
    if listed(prefixes, resolve, &spelled)
        .iter()
        .any(|standing| standing.is(extension))
    {
        return true;
    }
    let key = names.intern(extension.prefix.as_bytes());
    let Some(standing) = prefixes.get(key) else {
        prefixes.insert(key, Object::Dict(entry));
        return true;
    };
    if version < (2, 0) {
        return false;
    }
    // Each entry copied in as the direct object 7.12.1 asks for, and one
    // named twice copied once, as [`listed`] reads it.
    let standing = resolve(standing);
    let mut followed = BTreeSet::new();
    let mut every: Vec<Object> = match &*standing {
        Object::Array(entries) => entries
            .iter()
            .take(limits::MAX_ARRAY_LEN)
            .filter(|entry| first_mention(entry, &mut followed))
            .map(|entry| (*resolve(entry)).clone())
            .filter(|entry| matches!(entry, Object::Dict(_)))
            .collect(),
        Object::Dict(dict) => vec![Object::Dict(dict.clone())],
        _ => Vec::new(),
    };
    every.push(Object::Dict(entry));
    let value = match <[Object; 1]>::try_from(every) {
        Ok([one]) => one,
        Err(several) => Object::Array(several),
    };
    prefixes.insert(key, value);
    true
}

impl DocumentEditor {
    /// Declares a developer extension in the catalog's `/Extensions` (7.12),
    /// as an edit like any other.
    ///
    /// Returns whether the document declares it afterwards: true, changing
    /// nothing, where it already did. A second extension under a prefix makes
    /// the prefix's value an array in a document of PDF 2.0 or later; below
    /// 2.0 a prefix holds one, so the one standing stays and this returns
    /// false. False too, changing nothing, for a document with no catalog, an
    /// extension stating no base version or level, one whose base version is
    /// later than the document's, and a prefix that is empty or `Type`.
    ///
    /// An `/Extensions` that is an object of its own is written back to that
    /// object; one written in the catalog stays in it.
    ///
    /// A document of PDF 1.7 has room for one extension of a developer's:
    ///
    /// ```
    /// # use std::sync::Arc;
    /// # use tinker_pdf_cos::{
    /// #     extensions, CosDocument, DeveloperExtension, DocumentBuilder, DocumentEditor,
    /// # };
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_page(200.0, 100.0, |_| {});
    /// # let mut editor = DocumentEditor::new(Arc::new(CosDocument::open(builder.finish())?));
    /// let third_level = DeveloperExtension::new("ADBE", (1, 7), 3);
    /// assert!(editor.declare_extension(&third_level));
    /// assert!(!editor.declare_extension(&DeveloperExtension::new("ADBE", (1, 7), 8)));
    /// assert_eq!(extensions(&editor), [third_level]);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn declare_extension(&mut self, extension: &DeveloperExtension) -> bool {
        let _entry = self.enter("declare_extension");
        let key = self.intern(b"Extensions");
        let Some(catalog) = self.catalog() else {
            return false;
        };
        let (home, mut prefixes) = match catalog.get(key) {
            Some(Object::Ref(r)) => match self.get(*r) {
                Some(Object::Dict(dict)) => (Some(*r), dict),
                _ => (None, Dict::new()),
            },
            Some(Object::Dict(dict)) => (None, dict.clone()),
            _ => (None, Dict::new()),
        };
        let before = prefixes.clone();
        let declared = declare(
            &mut prefixes,
            extension,
            self.text_version(),
            self.document().names_table(),
            &|object| Resolve::resolve(self, object),
        );
        if !declared || prefixes == before {
            return declared;
        }
        match home {
            Some(home) => self.put(home, Object::Dict(prefixes)),
            None => {
                self.update_catalog(|catalog| {
                    catalog.insert(key, Object::Dict(prefixes));
                });
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::written_support::rewritten;
    use crate::{CosDocument, WriteMode, WriteOptions};

    /// 7.12.3 NOTE 1's two integers, and nothing that only looks like them.
    #[test]
    fn a_version_is_two_integers_and_a_full_stop() {
        assert_eq!(version(b"1.7"), Some((1, 7)));
        assert_eq!(version(b"2.0"), Some((2, 0)));
        assert_eq!(version(b"1.10"), Some((1, 10)), "not one and a tenth");
        for no in [
            &b""[..],
            b"2",
            b"2.",
            b".7",
            b"1.7.1",
            b"+1.7",
            b"1. 7",
            b"256.0",
            b"\xFF.1",
        ] {
            assert_eq!(version(no), None, "{no:?}");
        }
    }

    /// An `/Extensions` that is an object of its own is written back to that
    /// object, and the catalog that names it is left as it was.
    #[test]
    fn an_indirect_extensions_dictionary_is_extended_where_it_is() {
        let bytes = b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R /Extensions 3 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n\
3 0 obj\n<< /ADBE << /BaseVersion /1.7 /ExtensionLevel 3 >> >>\nendobj\n\
trailer\n<< /Size 4 /Root 1 0 R >>\n%%EOF\n";
        let doc = CosDocument::open(&bytes[..]).expect("opens");
        let adbe = DeveloperExtension::new("ADBE", (1, 7), 3);
        assert_eq!(extensions(&doc), std::slice::from_ref(&adbe));

        let mut editor = DocumentEditor::new(doc.into());
        assert!(editor.declare_extension(&adbe), "standing already");
        let glgr = DeveloperExtension::new("GLGR", (1, 7), 1_002);
        assert!(editor.declare_extension(&glgr));
        assert_eq!(extensions(&editor), [adbe.clone(), glgr.clone()]);
        let out = editor.save(&WriteOptions {
            mode: WriteMode::Incremental,
            ..WriteOptions::default()
        });
        let update = &out[bytes.len()..];
        assert!(update.windows(7).any(|w| w == b"3 0 obj"));
        assert!(!update.windows(7).any(|w| w == b"1 0 obj"));
        let again = rewritten("an extension added to an indirect list", &bytes[..], &out);
        assert_eq!(extensions(&again), [adbe, glgr]);
    }
}
