//! What a usage-rights signature grants (12.8.2.3, 12.8.4).
//!
//! The permissions dictionary's `/UR3`, and the `/UR` of the version before it, name a signature
//! that says nothing of what the document holds: whoever made it lets programs do more with the
//! document than they do for any. What it lets them is stated by the parameters of its `/UR`
//! transform (Table 255), and that is what is read here, by the table's own rules: which of its
//! rights the dictionary grants. Whether the signature holds is the verdict's to say
//! ([`crate::Verdict`]), and whether its signer is one who may grant anything is the caller's,
//! who says whom to trust. What a program then offers is that program's: no call of this engine
//! asks for one of these rights.

use std::collections::BTreeSet;
use std::mem::size_of;

use tinker_pdf_cos::resolve::Looked;
use tinker_pdf_cos::{Object, Resolve};

use crate::copies::Copies;

/// A right that a usage-rights signature can grant (12.8.2.3 Table 255), called by the entry of
/// the transform's parameters that names it and by its name there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum UsageRight {
    /// `/Document /FullSave`: to save the document with the form data and the annotations that
    /// were changed in it.
    DocumentFullSave,
    /// `/Annots /Create`: to add annotations.
    AnnotsCreate,
    /// `/Annots /Delete`: to take annotations away.
    AnnotsDelete,
    /// `/Annots /Modify`: to change annotations.
    AnnotsModify,
    /// `/Annots /Copy`: to copy annotations.
    AnnotsCopy,
    /// `/Annots /Import`: to take annotations in from a file.
    AnnotsImport,
    /// `/Annots /Export`: to write annotations to a file.
    AnnotsExport,
    /// `/Annots /Online`: to send comments to a server and have them from it. Of `/UR3` alone.
    AnnotsOnline,
    /// `/Annots /SummaryView`: to show the comments of the document summarised. Of `/UR3` alone.
    AnnotsSummaryView,
    /// `/Form /Add`: to add form fields.
    FormAdd,
    /// `/Form /Delete`: to take form fields away.
    FormDelete,
    /// `/Form /FillIn`: to save a document in which the form was filled in.
    FormFillIn,
    /// `/Form /Import`: to take form data in from an FDF, an XFDF or a text file.
    FormImport,
    /// `/Form /Export`: to write form data as FDF or XFDF.
    FormExport,
    /// `/Form /SubmitStandalone`: to submit form data when the document is not open in a Web
    /// browser.
    FormSubmitStandalone,
    /// `/Form /SpawnTemplate`: to make pages of the document's page templates.
    FormSpawnTemplate,
    /// `/Form /BarcodePlaintext`: to have the text of fields put into a two-dimensional barcode
    /// as it is. Of `/UR3` alone.
    FormBarcodePlaintext,
    /// `/Form /Online`: to use what a form does over a network, such as SOAP. Of `/UR3` alone.
    FormOnline,
    /// `/Signature /Modify`: to sign a signature field that is there, and to clear one.
    SignatureModify,
    /// `/EF /Create`: to add named embedded files.
    EfCreate,
    /// `/EF /Delete`: to take named embedded files away.
    EfDelete,
    /// `/EF /Modify`: to change named embedded files.
    EfModify,
    /// `/EF /Import`: to take named embedded files in.
    EfImport,
}

/// The rights in the order of the table: each with the entry it is named in, its name there, and
/// whether it is one that a signature under `/UR3` alone can grant.
const RIGHTS: [(UsageRight, &str, &str, bool); 23] = [
    (UsageRight::DocumentFullSave, "Document", "FullSave", false),
    (UsageRight::AnnotsCreate, "Annots", "Create", false),
    (UsageRight::AnnotsDelete, "Annots", "Delete", false),
    (UsageRight::AnnotsModify, "Annots", "Modify", false),
    (UsageRight::AnnotsCopy, "Annots", "Copy", false),
    (UsageRight::AnnotsImport, "Annots", "Import", false),
    (UsageRight::AnnotsExport, "Annots", "Export", false),
    (UsageRight::AnnotsOnline, "Annots", "Online", true),
    (UsageRight::AnnotsSummaryView, "Annots", "SummaryView", true),
    (UsageRight::FormAdd, "Form", "Add", false),
    (UsageRight::FormDelete, "Form", "Delete", false),
    (UsageRight::FormFillIn, "Form", "FillIn", false),
    (UsageRight::FormImport, "Form", "Import", false),
    (UsageRight::FormExport, "Form", "Export", false),
    (
        UsageRight::FormSubmitStandalone,
        "Form",
        "SubmitStandalone",
        false,
    ),
    (
        UsageRight::FormSpawnTemplate,
        "Form",
        "SpawnTemplate",
        false,
    ),
    (
        UsageRight::FormBarcodePlaintext,
        "Form",
        "BarcodePlaintext",
        true,
    ),
    (UsageRight::FormOnline, "Form", "Online", true),
    (UsageRight::SignatureModify, "Signature", "Modify", false),
    (UsageRight::EfCreate, "EF", "Create", false),
    (UsageRight::EfDelete, "EF", "Delete", false),
    (UsageRight::EfModify, "EF", "Modify", false),
    (UsageRight::EfImport, "EF", "Import", false),
];

/// The entries that name rights, in the order of the table.
const ENTRIES: [&str; 5] = ["Document", "Annots", "Form", "Signature", "EF"];

impl UsageRight {
    fn row(self) -> &'static (UsageRight, &'static str, &'static str, bool) {
        let own = RIGHTS.iter().find(|(right, ..)| *right == self);
        own.unwrap_or(&RIGHTS[0])
    }

    /// The entry of the transform's parameters that names it, such as `Annots`.
    #[must_use]
    pub fn entry(self) -> &'static str {
        self.row().1
    }

    /// Its name in that entry, such as `Create`.
    #[must_use]
    pub fn name(self) -> &'static str {
        self.row().2
    }

    /// Whether it lets the document be changed, other than by signing it.
    ///
    /// Signing brings its own save and no other, which is said of it in the table, and comments
    /// that are exchanged with a server are not said to be put into the document.
    pub(crate) fn modifies(self) -> bool {
        matches!(
            self,
            UsageRight::AnnotsCreate
                | UsageRight::AnnotsDelete
                | UsageRight::AnnotsModify
                | UsageRight::AnnotsImport
                | UsageRight::FormAdd
                | UsageRight::FormDelete
                | UsageRight::FormFillIn
                | UsageRight::FormImport
                | UsageRight::FormSpawnTemplate
                | UsageRight::EfCreate
                | UsageRight::EfDelete
                | UsageRight::EfModify
                | UsageRight::EfImport
        )
    }
}

/// What a usage-rights signature grants, as its dictionary says it (12.8.2.3 Table 255).
///
/// It is a claim of whoever signed it. It counts where the signature holds
/// ([`crate::Document::verify_signatures`]) and its signer is one who may grant it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct UsageRights {
    /// The rights, each once, in the order of [`UsageRight`].
    ///
    /// [`UsageRight::DocumentFullSave`] is among them where the dictionary names it, and where
    /// another implies it. In a document that has a signature under `/UR3` that is one that lets
    /// its annotations be changed, or, where [`UsageRights::restricts`], any that lets the
    /// document be; in one that has none it is any. The right to sign implies no save but its
    /// own.
    ///
    /// None are where [`UsageRights::version`] is one that the table does not define.
    pub granted: Vec<UsageRight>,
    /// `/P`: whether every program is to allow what is granted here, and what it allows for any
    /// document, and nothing else.
    pub restricts: bool,
    /// `/Msg`: what whoever granted them says of it, such as why.
    pub message: Option<String>,
    /// `/V`: the version of the parameters, where they state one. 2.2 is the only one there is,
    /// and the default.
    pub version: Option<String>,
    /// What the parameters have in the place of a right that grants nothing, each once.
    pub ignored: Vec<IgnoredRight>,
}

/// What stands where the parameters of a usage-rights signature name a right, and is none
/// ([`UsageRights::ignored`]).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[non_exhaustive]
pub struct IgnoredRight {
    /// The entry it is in, such as `Form`.
    pub entry: String,
    /// The name, which Table 255 does not define there, or defines for a signature under `/UR3`
    /// alone and this is one under `/UR`. `None` for what is not a name, or not an array of them.
    pub name: Option<String>,
}

/// Which entry of `/Perms` has the signature that grants, by which the table goes.
pub(super) struct GrantedBy {
    /// Whether it is `/UR3`, and not `/UR`.
    pub(super) is_ur3: bool,
    /// Whether the document has one under `/UR3` at all.
    pub(super) has_ur3: bool,
}

/// What the transform `reference` grants, for a signature that is where `by` says: nothing,
/// where there is no transform.
pub(super) fn read(
    doc: &dyn Resolve,
    reference: Option<&Object>,
    by: GrantedBy,
    copies: &mut Copies,
) -> UsageRights {
    let mut rights = UsageRights::default();
    let Some(reference) = reference.map(|reference| Looked::at(doc, reference)) else {
        return rights;
    };
    let reference = reference.as_dict();
    let params = reference.map(|own| Looked::key(doc, own, doc.intern(b"TransformParams")));
    let Some(params) = params.as_ref().and_then(|params| params.as_dict()) else {
        return rights;
    };
    let entry = |key: &str| Looked::key(doc, params, doc.intern(key.as_bytes()));

    rights.restricts = entry("P").as_bool() == Some(true);
    rights.message = copies.text(doc, params, b"Msg");
    // A name, and not a number: the table says so, and a version that is not known grants nothing.
    let version = entry("V");
    if !matches!(*version, Object::Null) {
        let name = version.as_name().and_then(|name| doc.name_bytes(name));
        let name = name
            .filter(|name| copies.charge(name.len()))
            .unwrap_or_default();
        rights.version = Some(String::from_utf8_lossy(&name).into_owned());
        if name.as_ref() != b"2.2" {
            return rights;
        }
    }

    let mut granted = BTreeSet::new();
    let mut ignored = BTreeSet::new();
    for key in ENTRIES {
        let mut ignore = |name: Option<&[u8]>| {
            let one = IgnoredRight {
                entry: key.to_owned(),
                name: name.map(|name| String::from_utf8_lossy(name).into_owned()),
            };
            let bytes = name.map_or(0, <[u8]>::len) + size_of::<IgnoredRight>() + key.len();
            if !ignored.contains(&one) && copies.charge(bytes) {
                ignored.insert(one);
            }
        };
        let names = entry(key);
        let names = match &*names {
            Object::Null => continue,
            Object::Array(names) => names,
            _ => {
                ignore(None);
                continue;
            }
        };
        for name in names {
            let name = Looked::at(doc, name).as_name();
            let name = name.and_then(|name| doc.name_bytes(name));
            let known = RIGHTS.iter().find(|(_, entry, own, for_ur3)| {
                *entry == key && name.as_deref() == Some(own.as_bytes()) && (by.is_ur3 || !for_ur3)
            });
            match known {
                Some((right, ..)) => _ = granted.insert(*right),
                None => ignore(name.as_deref()),
            }
        }
    }
    let of_any = rights.restricts || !by.has_ur3;
    let implies = |right: &UsageRight| right.modifies() && (of_any || right.entry() == "Annots");
    if granted.iter().any(implies) {
        granted.insert(UsageRight::DocumentFullSave);
    }
    rights.granted = granted.into_iter().collect();
    rights.ignored = ignored.into_iter().collect();
    rights
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_right_has_its_row_and_no_other() {
        let mut rights = BTreeSet::new();
        for (right, entry, name, _) in RIGHTS {
            assert!(rights.insert(right), "{right:?} twice");
            assert_eq!((right.entry(), right.name()), (entry, name));
            assert_eq!(
                format!("{right:?}").to_lowercase(),
                format!("{entry}{name}").to_lowercase()
            );
            assert!(ENTRIES.contains(&entry));
        }
        let in_order: Vec<UsageRight> = rights.into_iter().collect();
        assert_eq!(in_order, RIGHTS.map(|(right, ..)| right));
        assert_eq!(UsageRight::EfImport as usize + 1, RIGHTS.len());
    }
}
