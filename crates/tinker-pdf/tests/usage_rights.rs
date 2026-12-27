//! Usage-rights signatures (12.8.2.3, 12.8.4): what the catalog's `/Perms /UR3` grants, and what
//! becomes of it with what a later revision changes.
//!
//! The engine grants no rights, so the documents are laid out here, and signed over all of their
//! bytes with a real key (`signer_support`) where the verdict is asked: what it says of one of
//! these signatures is what it says of any. The rights are written out from Table 255 by hand,
//! with what each is a right to, and not taken from the engine's own table of them.

#![cfg_attr(
    not(feature = "full"),
    allow(
        dead_code,
        unused_imports,
        unused_variables,
        reason = "a build that leaves some of the parts out runs the tests of the others"
    )
)]

mod look_support;
mod render_support;
mod signer_support;
mod written_support;

use look_support::pdf_file;
use signer_support::{anchors, covered_in_place, holds, signed_in_place, RsaSigner};
use tinker_pdf::signature::{UsageRight, UsageRights};
use tinker_pdf::{
    annotate, Annotation, Coverage, Document, DocumentDigest, DocumentEditor, NewField,
    NewFieldKind, ObjRef, Object, Rect, WriteMode, WriteOptions,
};
#[cfg(feature = "signing")]
use tinker_pdf::{SigningRequest, SigningTarget};
use written_support::rewritten;

/// The rights of Table 255: the entry each is named in, its name there, and whether it is one of
/// those that a signature under `/UR3` alone can grant.
const RIGHTS: [(&str, &str, UsageRight, bool); 23] = [
    ("Document", "FullSave", UsageRight::DocumentFullSave, false),
    ("Annots", "Create", UsageRight::AnnotsCreate, false),
    ("Annots", "Delete", UsageRight::AnnotsDelete, false),
    ("Annots", "Modify", UsageRight::AnnotsModify, false),
    ("Annots", "Copy", UsageRight::AnnotsCopy, false),
    ("Annots", "Import", UsageRight::AnnotsImport, false),
    ("Annots", "Export", UsageRight::AnnotsExport, false),
    ("Annots", "Online", UsageRight::AnnotsOnline, true),
    ("Annots", "SummaryView", UsageRight::AnnotsSummaryView, true),
    ("Form", "Add", UsageRight::FormAdd, false),
    ("Form", "Delete", UsageRight::FormDelete, false),
    ("Form", "FillIn", UsageRight::FormFillIn, false),
    ("Form", "Import", UsageRight::FormImport, false),
    ("Form", "Export", UsageRight::FormExport, false),
    (
        "Form",
        "SubmitStandalone",
        UsageRight::FormSubmitStandalone,
        false,
    ),
    (
        "Form",
        "SpawnTemplate",
        UsageRight::FormSpawnTemplate,
        false,
    ),
    (
        "Form",
        "BarcodePlaintext",
        UsageRight::FormBarcodePlaintext,
        true,
    ),
    ("Form", "Online", UsageRight::FormOnline, true),
    ("Signature", "Modify", UsageRight::SignatureModify, false),
    ("EF", "Create", UsageRight::EfCreate, false),
    ("EF", "Delete", UsageRight::EfDelete, false),
    ("EF", "Modify", UsageRight::EfModify, false),
    ("EF", "Import", UsageRight::EfImport, false),
];

const NAME: ObjRef = ObjRef { num: 5, gen: 0 };
const SQUARE: ObjRef = ObjRef { num: 7, gen: 0 };
const GRANT: ObjRef = ObjRef { num: 8, gen: 0 };

/// A page with a text field, `Name`, a place to sign, `Sign`, and a square, in a document whose
/// `/Perms` is `perms`. Object 8 is a signature, with room for its value, that has `references`.
fn document_with(perms: &str, references: &str) -> Vec<u8> {
    document_having(&format!("/Perms << {perms} >>"), references, &[])
}

/// The document of [`document_with`] whose catalog says `more`, and which has the objects `others`
/// after its own, the first of them object 9.
fn document_having(more: &str, references: &str, others: &[&str]) -> Vec<u8> {
    let field = "/Type /Annot /Subtype /Widget /P 3 0 R";
    let bodies = [
        format!("<< /Type /Catalog /Pages 2 0 R /AcroForm 4 0 R {more} >>"),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Resources << >> \
         /Annots [5 0 R 6 0 R 7 0 R] >>"
            .to_owned(),
        "<< /Fields [5 0 R 6 0 R] /SigFlags 1 /DA (/Helv 12 Tf 0 g) /DR << /Font << /Helv \
         << /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >> \
         >> >> >>"
            .to_owned(),
        format!("<< {field} /FT /Tx /T (Name) /Rect [20 200 200 220] /F 4 >>"),
        format!("<< {field} /FT /Sig /T (Sign) /Rect [0 0 0 0] /F 132 >>"),
        "<< /Type /Annot /Subtype /Square /P 3 0 R /Rect [20 20 80 60] /C [1 0 0] /F 4 \
         /Contents (A square) >>"
            .to_owned(),
        format!(
            "<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /adbe.pkcs7.detached \
             /ByteRange [0 0000000000 0000000000 0000000000] /Contents <{}> \
             /Reference [{references}] >>",
            "0".repeat(4096)
        ),
    ];
    let bodies = bodies.into_iter().map(String::into_bytes);
    let others = others.iter().map(|other| other.as_bytes().to_vec());
    pdf_file(&bodies.chain(others).collect::<Vec<Vec<u8>>>())
}

/// The reference of a signature that grants what `rights` says.
fn transform(rights: &str) -> String {
    format!(
        "<< /Type /SigRef /TransformMethod /UR3 /TransformParams \
         << /Type /TransformParams /V /2.2 {rights} >> >>"
    )
}

/// A document whose `/Perms` names, as `key`, a signature that grants what `rights` says.
fn granting(key: &str, rights: &str) -> Vec<u8> {
    document_with(&format!("/{key} 8 0 R"), &transform(rights))
}

#[track_caller]
fn opened(bytes: &[u8]) -> Document {
    Document::open(bytes.to_vec()).expect("it opens")
}

/// What the one signature of `bytes` grants.
#[track_caller]
fn rights_of(bytes: &[u8]) -> UsageRights {
    let signatures = opened(bytes).signatures();
    let [signature] = &signatures[..] else {
        panic!("{} signatures", signatures.len());
    };
    assert!(signature.is_usage_rights());
    signature.usage_rights.clone().expect("it is for that")
}

// ---- the exit criterion ------------------------------------------------------

/// A document for each right there is: the signature that grants it verifies, over the whole of
/// the document, and the right is what is reported of it, with the save that one implies which
/// lets the annotations be changed.
#[test]
fn each_right_is_reported_and_its_signature_holds() {
    for (entry, name, right, _) in RIGHTS {
        let bytes = signed_in_place(granting("UR3", &format!("/{entry} [/{name}]")));
        let document = opened(&bytes);
        let signatures = document.signatures();
        assert_eq!(signatures.len(), 1, "/{entry} /{name}");
        assert_eq!(signatures[0].coverage, Coverage::WholeFile);
        assert!(signatures[0].modifications(&document).is_unmodified());
        let verdicts = document.verify_signatures(&anchors(), None);
        assert_eq!(verdicts.len(), 1);
        holds(&verdicts[0]);

        let rights = rights_of(&bytes);
        let mut granted = vec![right];
        if entry == "Annots" && ["Create", "Delete", "Modify", "Import"].contains(&name) {
            granted.insert(0, UsageRight::DocumentFullSave);
        }
        assert_eq!(rights.granted, granted);
        assert_eq!((right.entry(), right.name()), (entry, name));
        assert_eq!(rights.version.as_deref(), Some("2.2"));
        assert!(!rights.restricts && rights.message.is_none() && rights.ignored.is_empty());
    }
}

/// What a signature grants is what its dictionary says, and whether it holds is another matter:
/// a byte of the document that is not as it was signed is told by the verdict.
#[test]
fn what_is_granted_is_a_claim_that_the_verdict_is_asked_of() {
    let mut bytes = signed_in_place(granting("UR3", "/Form [/FillIn] /Msg (For our clients)"));
    let square = b"(A square)";
    let at = bytes.windows(square.len()).position(|at| at == square);
    bytes[at.expect("what the square says") + 1] = b'B';
    let document = opened(&bytes);
    let verdicts = document.verify_signatures(&anchors(), None);
    assert_eq!(verdicts[0].document_digest, DocumentDigest::Differs);
    let rights = rights_of(&bytes);
    assert_eq!(rights.granted, [UsageRight::FormFillIn]);
    assert_eq!(rights.message.as_deref(), Some("For our clients"));
}

// ---- what the table says beside the names ------------------------------------

/// Table 255 on `FullSave`: a right that lets the document be modified implies it, but in a
/// document with a signature under `/UR3`, where one of `/Annots` alone does, unless the
/// dictionary restricts the document to what it grants. The right to sign implies none.
#[test]
fn what_implies_a_save_goes_by_the_entry_and_by_what_is_restricted() {
    let saves = |bytes: &[u8]| {
        rights_of(bytes)
            .granted
            .contains(&UsageRight::DocumentFullSave)
    };
    // The rights that are there to change something, and whether it is an annotation.
    let of_change = |entry: &str, name: &str| match entry {
        "Annots" | "EF" => matches!(name, "Create" | "Delete" | "Modify" | "Import"),
        "Form" => matches!(
            name,
            "Add" | "Delete" | "FillIn" | "Import" | "SpawnTemplate"
        ),
        _ => false,
    };
    for (entry, name, _, is_of_ur3) in RIGHTS {
        let what = format!("/{entry} [/{name}]");
        let changes = of_change(entry, name);
        let is_itself = entry == "Document";
        let under_ur3 = is_itself || (changes && entry == "Annots");
        assert_eq!(saves(&granting("UR3", &what)), under_ur3, "{what}");
        let restricted = format!("{what} /P true");
        let any = is_itself || changes;
        assert_eq!(saves(&granting("UR3", &restricted)), any, "{restricted}");
        assert_eq!(
            saves(&granting("UR", &what)),
            any && !is_of_ur3,
            "/UR {what}"
        );
    }

    // One of each, and what the older one implies goes by the document having the newer.
    let fill = "<< /TransformMethod /UR /TransformParams << /Form [/FillIn] >> >>";
    let other = "/UR3 << /Type /Sig /ByteRange [0 1 2 3] /Contents <00> >>";
    let both = opened(&document_with(&format!("/UR 8 0 R {other}"), fill));
    let signatures = both.signatures();
    let granted = signatures
        .iter()
        .map(|of| of.usage_rights.clone().expect("rights").granted);
    let granted: Vec<Vec<UsageRight>> = granted.collect();
    assert_eq!(granted, [vec![UsageRight::FormFillIn], Vec::new()]);
}

/// What stands in the place of a right and is none grants nothing, and is named, once.
#[test]
fn what_is_no_right_is_named_and_grants_nothing() {
    let ignored = |bytes: &[u8]| {
        let rights = rights_of(bytes);
        let ignored = rights.ignored.into_iter().map(|one| (one.entry, one.name));
        (rights.granted, ignored.collect::<Vec<_>>())
    };
    let named = |entry: &str, name: &str| (entry.to_owned(), Some(name.to_owned()));
    let unnamed = |entry: &str| (entry.to_owned(), None);

    // A name of another entry, one that nobody knows, what is no name, and no array of them.
    let odd = "/Form [/FillIn /Create /Create /create (Add) null 9 0 R /FillIn] /EF /Create \
               /Annots [] /Signature [/Modify]";
    let (granted, others) = ignored(&granting("UR3", odd));
    assert_eq!(
        granted,
        [UsageRight::FormFillIn, UsageRight::SignatureModify]
    );
    let expected = [
        unnamed("EF"),
        unnamed("Form"),
        named("Form", "Create"),
        named("Form", "create"),
    ];
    assert_eq!(others, expected);

    // PDF 1.6 has four more, for a signature under `/UR3` and for no other.
    for (entry, name, right, _) in RIGHTS.iter().filter(|(.., is_of_ur3)| *is_of_ur3) {
        let rights = format!("/{entry} [/{name}]");
        assert_eq!(
            ignored(&granting("UR3", &rights)),
            (vec![*right], Vec::new())
        );
        assert_eq!(
            ignored(&granting("UR", &rights)),
            (Vec::new(), vec![named(entry, name)])
        );
    }
}

/// A version that is not the table's one grants nothing, whatever is named beside it, and
/// neither does a signature with no transform of the kind, or one that `/Perms` does not name.
#[test]
fn a_dictionary_that_is_not_the_tables_grants_nothing() {
    let transform = |params: &str| {
        let transform = format!("<< /TransformMethod /UR3 /TransformParams << {params} >> >>");
        rights_of(&document_with("/UR3 8 0 R", &transform))
    };
    let fill = "/Form [/FillIn] /Msg (Why) /P true";
    assert_eq!(transform(fill).granted.len(), 2, "2.2 is the default");
    assert_eq!(transform(fill).version, None);
    for (version, stated) in [("/2.3", "2.3"), ("/#20", " "), ("2.2", ""), ("(2.2)", "")] {
        let rights = transform(&format!("{fill} /V {version}"));
        assert!(rights.granted.is_empty(), "{version}");
        assert_eq!(rights.version.as_deref(), Some(stated));
        assert_eq!(
            rights.message.as_deref(),
            Some("Why"),
            "what it says is told"
        );
        assert!(rights.restricts);
    }

    for references in [
        "",
        "<< /TransformMethod /UR3 >>",
        "<< /TransformMethod /UR3 /TransformParams 9 >>",
    ] {
        let none = rights_of(&document_with("/UR3 8 0 R", references));
        assert_eq!(none, UsageRights::default(), "{references}");
    }
    let certifies = "<< /TransformMethod /DocMDP >> << /TransformMethod /UR /TransformParams \
                     << /Form [/FillIn] >> >>";
    let document = opened(&document_with("/DocMDP 8 0 R", certifies));
    let signatures = document.signatures();
    assert!(signatures[0].certification.is_some() && signatures[0].usage_rights.is_none());
    assert!(!signatures[0].is_usage_rights());
}

// ---- what a later revision does to it ----------------------------------------

/// What is done to a document, by its name, and the rights any of which is one to do it.
type Change = (&'static str, fn(&mut DocumentEditor), &'static [UsageRight]);

const CHANGES: [Change; 9] = [
    (
        "a field is filled in",
        |editor| editor.fill_field("Name", "Ada").map(drop).expect("a field"),
        &[UsageRight::FormFillIn, UsageRight::FormImport],
    ),
    (
        "a field is added",
        |editor| {
            let kind = NewFieldKind::Text {
                page: 0,
                rect: Rect {
                    x0: 20.0,
                    y0: 150.0,
                    x1: 200.0,
                    y1: 170.0,
                },
                value: Some("new".to_owned()),
                max_len: None,
            };
            editor
                .add_field(&NewField::new("Another", kind))
                .expect("a field");
        },
        &[UsageRight::FormAdd],
    ),
    (
        "a field is taken away",
        |editor| {
            without(editor, ObjRef::new(4, 0), b"Fields", NAME);
            without(editor, ObjRef::new(3, 0), b"Annots", NAME);
            editor.delete(NAME);
        },
        &[UsageRight::FormDelete],
    ),
    (
        "a comment is added",
        |editor| {
            let quad = [40.0, 240.0, 90.0, 240.0, 40.0, 220.0, 90.0, 220.0];
            annotate::add(editor, 0, &Annotation::highlight(&[quad])).expect("a comment");
        },
        &[UsageRight::AnnotsCreate, UsageRight::AnnotsImport],
    ),
    (
        "a comment is changed",
        |editor| {
            let mut square = annotate::read(editor, SQUARE).expect("the square");
            square.contents = Some("Another square".to_owned());
            annotate::update(editor, SQUARE, &square).expect("the square");
        },
        &[UsageRight::AnnotsModify, UsageRight::AnnotsImport],
    ),
    (
        "a comment is taken away",
        |editor| {
            annotate::remove(editor, SQUARE)
                .map(drop)
                .expect("the square")
        },
        &[UsageRight::AnnotsDelete],
    ),
    (
        "a page is turned",
        |editor| assert!(editor.rotate_page(0, 90)),
        &[],
    ),
    (
        "the catalog is changed",
        |editor| assert!(editor.set_language(Some("en"))),
        &[],
    ),
    (
        "what grants is written again",
        |editor| {
            let mut own = editor
                .get(GRANT)
                .expect("it")
                .as_dict()
                .expect("it")
                .clone();
            own.insert(editor.intern(b"Name"), Object::Null);
            editor.put(GRANT, Object::Dict(own));
        },
        &[],
    ),
];

/// Takes `item` out of the array `key` of the dictionary that `of` is.
fn without(editor: &mut DocumentEditor, of: ObjRef, key: &[u8], item: ObjRef) {
    let key = editor.intern(key);
    let mut dict = editor.get(of).expect("it").as_dict().expect("it").clone();
    let mut items = dict
        .get(key)
        .and_then(Object::as_array)
        .expect("a list")
        .to_vec();
    items.retain(|one| *one != Object::Ref(item));
    dict.insert(key, Object::Array(items));
    editor.put(of, Object::Dict(dict));
}

fn incremental() -> WriteOptions {
    WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    }
}

/// Whether the signature that grants says, of all that came after it, that it is permitted.
#[track_caller]
fn is_permitted(document: &Document) -> bool {
    let signatures = document.signatures();
    let mut grants = signatures.iter().filter(|of| of.is_usage_rights());
    let grants = grants.next().expect("the signature that grants");
    let report = grants.modifications(document);
    assert!(!report.is_unmodified());
    assert_eq!(report.usage_rights, grants.usage_rights);
    let refused = report.disallowed().count();
    refused == 0
}

/// 12.8.2.3: a change that is not permitted by what the signature grants ends it. Each change is
/// made to a document in which one right is granted, for each right there is, and is one that is
/// permitted where the right is one to it, and not where it is another.
#[test]
fn a_later_change_is_held_to_the_rights() {
    for (entry, name, right, _) in RIGHTS {
        let bytes = covered_in_place(granting("UR3", &format!("/{entry} [/{name}]")));
        for (what, change, rights) in &CHANGES {
            let mut editor = opened(&bytes).editor();
            change(&mut editor);
            let changed = rewritten(what, &bytes, editor.save(&incremental()));
            assert_eq!(
                is_permitted(&changed),
                rights.contains(&right),
                "{what}, by {right:?}"
            );
        }
    }
}

/// Signing a field that is there is a right of its own, a new field to sign in takes the right to
/// add one too, and what grants says the same of a clear.
#[cfg(feature = "signing")]
#[test]
fn a_signature_takes_the_right_to_sign() {
    let sign = |bytes: &[u8], target: SigningTarget| {
        let signer = RsaSigner::committed();
        let mut request = SigningRequest::new(target, &signer);
        request.reserve = 2048;
        let signed = opened(bytes).editor().save_signed(&incremental(), &request);
        rewritten("a document signed", bytes, signed.expect("it is signed"))
    };
    let there = || SigningTarget::Field("Sign".to_owned());
    let new = || SigningTarget::NewInvisibleField {
        name: "Another".to_owned(),
    };
    for (rights, of_there, of_new) in [
        ("/Signature [/Modify]", true, false),
        ("/Signature [/Modify] /Form [/Add]", true, true),
        ("/Form [/Add /FillIn]", false, false),
        ("/Signature [/Modify] /V /3", false, false),
    ] {
        let transform = format!("<< /TransformMethod /UR3 /TransformParams << {rights} >> >>");
        let bytes = covered_in_place(document_with("/UR3 8 0 R", &transform));
        assert_eq!(is_permitted(&sign(&bytes, there())), of_there, "{rights}");
        assert_eq!(is_permitted(&sign(&bytes, new())), of_new, "{rights}");
    }

    // The signature that grants verifies over its own revision all the same.
    let granted = signed_in_place(granting("UR3", "/Signature [/Modify]"));
    let signed = sign(&granted, there());
    let verdicts = signed.verify_signatures(&anchors(), None);
    let signatures = signed.signatures();
    assert_eq!(signatures.len(), 2);
    for (signature, verdict) in signatures.iter().zip(&verdicts) {
        holds(verdict);
        let is_later = signature.coverage == Coverage::WholeFile;
        assert_eq!(signature.usage_rights.is_some(), !is_later);
    }
}

/// A page made of a template is what one right is to, with the field that is on it, and no other
/// right is to that.
#[test]
fn a_page_of_a_template_takes_the_right_to_make_one() {
    let more = "/Perms << /UR3 8 0 R >> /Names << /Templates << /Names [(SLIP) 9 0 R] >> >>";
    let others = [
        "<< /Type /Template /MediaBox [0 0 100 100] /Resources << >> /Contents 10 0 R \
         /Annots [11 0 R] >>",
        "<< /Length 13 >>\nstream\n0 0 9 9 re f \nendstream",
        "<< /Type /Annot /Subtype /Widget /P 9 0 R /FT /Tx /T (Item) /Rect [20 20 80 40] /F 4 >>",
    ];
    for (rights, is_let) in [
        ("/Form [/SpawnTemplate]", true),
        (
            "/Form [/Add /FillIn /Import] /Annots [/Create /Import]",
            false,
        ),
    ] {
        let file = covered_in_place(document_having(more, &transform(rights), &others));
        let document = opened(&file);
        let mut editor = document.editor();
        editor.spawn_page(b"SLIP", 1).expect("a page");
        let made = rewritten("a page of a template", &file, editor.save(&incremental()));
        assert_eq!(made.page_count(), 2);
        assert_eq!(is_permitted(&made), is_let, "{rights}");
    }
}
