//! A signature cleared (12.7.4.5): `signature::clear` and `signature::clear_certification`.
//!
//! What a clear has to do is said of two documents at once. In the revision that is saved, the
//! field is a place to sign again and nothing says that a signature was in it; in the one that
//! was signed, which is the start of the same file to the byte, the signature verifies as it
//! did. Every signature here is a real one, so that both can be asked
//! (`signer_support`).
//!
//! What the other signatures of a document do not permit is refused, and what that is is held
//! to what they say afterwards: `the_refusals_are_what_the_report_would_be` makes each change
//! that was refused behind the call's back and asks `Signature::modifications`, which reads the
//! cross-reference tables and has not heard of the call.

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

use look_support::{pdf_file, stream_object};
use signer_support::{anchors, holds, RsaSigner};
use tinker_pdf::signature::{clear, clear_certification, ClearSignatureError};
use tinker_pdf::{
    Anchor, Certification, Coverage, Date, Document, DocumentBuilder, DocumentEditor, FieldKind,
    FieldLock, FieldValue, NewField, NewFieldKind, ObjRef, Rect, Signature, Touched, WriteMode,
    WriteOptions,
};
#[cfg(feature = "signing")]
use tinker_pdf::{SignatureAppearance, SigningRequest, SigningTarget};
use written_support::{authored, rewritten, Handed, Key, Locked};

const SEAL: Rect = Rect {
    x0: 20.0,
    y0: 20.0,
    x1: 180.0,
    y1: 80.0,
};

fn incremental() -> WriteOptions {
    WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    }
}

/// A page with a text field, `Name`, and three places to sign: `Author`, `Approval` and
/// `Second`.
fn form() -> Vec<u8> {
    let mut builder = DocumentBuilder::new();
    builder.add_page(200.0, 300.0, |page| {
        page.fill_rect(10.0, 280.0, 9.0, 9.0, 0.5)
    });
    let blank = authored("a page", builder.finish());
    let mut editor = blank.editor();
    let place = |at: f64| Rect {
        x0: 20.0,
        y0: at,
        x1: 180.0,
        y1: at + 20.0,
    };
    let name = NewFieldKind::Text {
        page: 0,
        rect: place(200.0),
        value: Some("Ada".to_owned()),
        max_len: None,
    };
    let sign = |at: f64| NewFieldKind::Signature {
        page: 0,
        rect: place(at),
    };
    for (called, kind) in [
        ("Name", name),
        ("Author", sign(170.0)),
        ("Approval", sign(140.0)),
        ("Second", sign(110.0)),
    ] {
        let made = editor.add_field(&NewField::new(called, kind));
        made.expect("a field is made");
    }
    let form = editor.save(&WriteOptions::default());
    authored("a form", &form);
    form
}

/// `bytes` signed at `target` as `ask` has it, by an update of them.
#[cfg(feature = "signing")]
#[track_caller]
fn signed_at(
    bytes: &[u8],
    target: SigningTarget,
    ask: impl FnOnce(&mut SigningRequest<'_>),
) -> Vec<u8> {
    let signer = RsaSigner::committed();
    let mut request = SigningRequest::new(target, &signer);
    request.reserve = 2048;
    ask(&mut request);
    let document = Document::open(bytes.to_vec()).expect("it opens");
    let signed = document.editor().save_signed(&incremental(), &request);
    let signed = signed.expect("it is signed");
    rewritten("a document signed", bytes, &signed);
    signed
}

/// The field called `field` of `bytes` signed.
#[cfg(feature = "signing")]
#[track_caller]
fn signed(bytes: &[u8], field: &str) -> Vec<u8> {
    signed_at(bytes, SigningTarget::Field(field.to_owned()), |_| {})
}

/// `bytes` with what `edit` does to them saved behind them.
#[track_caller]
fn updated(bytes: &[u8], edit: impl FnOnce(&mut DocumentEditor)) -> Vec<u8> {
    let document = Document::open(bytes.to_vec()).expect("it opens");
    let mut editor = document.editor();
    edit(&mut editor);
    let saved = editor.save(&incremental());
    assert!(saved.starts_with(bytes), "what was there stays");
    rewritten("a document updated", bytes, &saved);
    saved
}

#[track_caller]
fn opened(bytes: &[u8]) -> Document {
    Document::open(bytes.to_vec()).expect("it opens")
}

#[cfg(feature = "signing")]
#[track_caller]
fn signature_of(document: &Document, field: &str) -> Signature {
    let signatures = document.signatures().into_iter();
    let mut its = signatures.filter(|signature| signature.field.as_deref() == Some(field));
    let found = its.next().expect("the field is signed");
    assert!(its.next().is_none(), "by one signature");
    found
}

/// Holds the signature of `field` in `document` to verify, over what it covers.
#[cfg(feature = "signing")]
#[track_caller]
fn verifies(document: &Document, field: &str) {
    let signatures = document.signatures().into_iter();
    let mut verdicts = signatures.zip(document.verify_signatures(&anchors(), None));
    let is_its = |(signature, _): &(Signature, _)| signature.field.as_deref() == Some(field);
    let (_, verdict) = verdicts.find(is_its).expect("the field is signed");
    holds(&verdict);
}

/// The kind and the value of the field called `name`.
#[track_caller]
fn field_of(document: &Document, name: &str) -> (FieldKind, FieldValue) {
    let mut fields = document.form_fields().into_iter();
    let field = fields.find(|field| field.name == name);
    let field = field.expect("the field is there");
    (field.kind, field.value)
}

/// What the widget of `field` draws, or `None` where it has no look.
fn look_of(document: &Document, field: ObjRef) -> Option<String> {
    let cos = document.cos();
    let object = cos.get(field).expect("the widget");
    let looks = object
        .as_dict()
        .expect("a dictionary")
        .get(cos.intern(b"AP"))?;
    let looks = cos.resolve(looks);
    let looks = looks.as_dict().expect("a dictionary of looks");
    assert_eq!(looks.len(), 1, "a normal look and no other");
    let normal = looks.get_ref(cos.intern(b"N")).expect("a stream");
    let drawn = cos.stream_decoded(normal).expect("its operators");
    Some(String::from_utf8(drawn).expect("operators"))
}

/// The catalog's `/AcroForm /SigFlags` (12.7.2 Table 219), and whether it has `/Perms`.
fn said_of_signatures(document: &Document) -> (Option<i64>, bool) {
    let cos = document.cos();
    let catalog = cos.catalog().expect("a catalog");
    let form = cos.resolve_key(&catalog, cos.intern(b"AcroForm"));
    let form = form.as_dict().expect("a form");
    let flags = cos.resolve_key(form, cos.intern(b"SigFlags")).as_int();
    (flags, catalog.contains_key(cos.intern(b"Perms")))
}

// ---- the exit criterion ------------------------------------------------------

/// The field is unsigned in the revision that is saved, down to what it draws and to what the
/// document says of having signatures, and the revision that was signed still verifies whole.
#[cfg(feature = "signing")]
#[test]
fn a_cleared_field_is_unsigned_and_the_revision_before_still_verifies() {
    let base = form();
    let target = SigningTarget::NewVisibleField {
        name: "Seal".to_owned(),
        page: 0,
        rect: SEAL,
        appearance: SignatureAppearance::new(),
    };
    let sealed = signed_at(&base, target, |request| {
        request.name = Some("Ada Lovelace".to_owned());
        request.signed_at = Some(Date {
            year: 2026,
            month: 12,
            day: 27,
            hour: 10,
            minute: 0,
            second: 0,
            utc_offset_minutes: Some(0),
        });
    });
    let before = opened(&sealed);
    let signature = signature_of(&before, "Seal");
    let (field, value) = (signature.field_ref, signature.value_ref);
    let (field, value) = (field.expect("an object"), value.expect("an object"));
    let seal = look_of(&before, field).expect("the seal");
    assert!(seal.contains("Ada Lovelace"), "{seal}");
    assert_eq!(said_of_signatures(&before), (Some(3), false));

    let cleared = updated(&sealed, |editor| {
        let done = clear(editor, "Seal").expect("nothing is against it");
        assert_eq!((done.field, done.covered_by), (field, Vec::new()));
    });
    let after = opened(&cleared);
    assert!(after.signatures().is_empty());
    assert!(after.verify_signatures(&anchors(), None).is_empty());
    let unsigned = (FieldKind::Signature, FieldValue::None);
    assert_eq!(field_of(&after, "Seal"), unsigned, "a place to sign");
    assert_eq!(look_of(&after, field).as_deref(), Some(""), "an empty box");
    assert!(after.cos().get(value).is_ok_and(|gone| gone.is_null()));
    assert_eq!(said_of_signatures(&after), (Some(1), false));

    // What was signed is the start of the file, and is what it was.
    let signed = after
        .at_revision(before.revision_count())
        .expect("a revision");
    assert_eq!(signed.cos().bytes(), sealed);
    assert_eq!(signature_of(&signed, "Seal").coverage, Coverage::WholeFile);
    verifies(&signed, "Seal");

    // And the place takes another.
    let again = opened(&self::signed(&cleared, "Seal"));
    assert_eq!(signature_of(&again, "Seal").coverage, Coverage::WholeFile);
    verifies(&again, "Seal");
    assert_eq!(said_of_signatures(&again).0, Some(3));
}

/// A signature that another was made over is cleared as any is. The other keeps what it proves,
/// over its own revision, and says that the field was changed after it.
#[cfg(feature = "signing")]
#[test]
fn a_signature_that_was_signed_over_is_cleared_and_told_of() {
    let both = signed(&signed(&form(), "Approval"), "Second");
    let cleared = updated(&both, |editor| {
        let done = clear(editor, "Approval").expect("nothing is against it");
        assert_eq!(done.covered_by, ["Second"]);
    });
    let document = opened(&cleared);
    let second = signature_of(&document, "Second");
    assert_eq!(document.signatures().len(), 1);
    assert_eq!(second.coverage, Coverage::Revision { index: 1 });
    verifies(&document, "Second");
    let report = second.modifications(&document);
    assert_eq!(report.disallowed().count(), 0, "it restricts nothing");
    let is_told = |of: &tinker_pdf::Modification| matches!(&of.what, Touched::FormField { name: Some(name), .. } if name == "Approval");
    assert!(report.changes.iter().any(is_told), "{:?}", report.changes);
    assert_eq!(said_of_signatures(&document).0, Some(3), "one is left");

    // The one that covers the other goes first, and then nothing covers it.
    let neither = updated(&both, |editor| {
        let names = |field: &str, editor: &mut DocumentEditor| {
            clear(editor, field)
                .expect("nothing is against it")
                .covered_by
        };
        assert!(names("Second", editor).is_empty());
        assert!(names("Approval", editor).is_empty());
    });
    let neither = opened(&neither);
    assert!(neither.signatures().is_empty());
    assert_eq!(said_of_signatures(&neither).0, Some(1));
    let both = neither.at_revision(neither.revision_count() - 1);
    let both = both.expect("the revision both are in");
    for field in ["Approval", "Second"] {
        verifies(&both, field);
    }
}

// ---- what is against it ------------------------------------------------------

/// What a certification and a lock permit, asked of the call and of the report over what is
/// saved: at each level and at none, with each shape of a lock and with none, the one refuses
/// what the other says is not permitted and nothing else.
#[cfg(feature = "signing")]
#[test]
fn the_refusals_are_what_the_report_would_be() {
    let base = form();
    let levels = [
        None,
        Some(Certification::NoChanges),
        Some(Certification::FormFillAndSigning),
        Some(Certification::FormFillSigningAndAnnotations),
    ];
    let only = |name: &str| vec![name.to_owned()];
    let locks = [
        None,
        Some(FieldLock::All),
        Some(FieldLock::Include(only("Approval"))),
        Some(FieldLock::Include(only("Name"))),
        Some(FieldLock::Exclude(only("Approval"))),
        Some(FieldLock::Exclude(only("Name"))),
    ];
    let mut refused = Vec::new();
    for level in levels {
        for lock in &locks {
            let what = format!("{level:?}, {lock:?}");
            // The author signs last, so that nothing but the clear comes after it.
            let approved = signed(&base, "Approval");
            let author = SigningTarget::Field("Author".to_owned());
            let certified = signed_at(&approved, author, |request| {
                request.certification = level;
                request.field_lock = lock.clone();
            });

            let document = opened(&certified);
            let mut editor = document.editor();
            editor.keep_journal();
            let untouched = editor.save(&incremental());
            let done = clear(&mut editor, "Approval");
            if done.is_err() {
                assert!(editor.save(&incremental()) == untouched, "{what}");
                assert_eq!(editor.undo(), None, "{what}: it is no entry");
            }

            // The same change by whoever does not ask.
            let approval = signature_of(&document, "Approval").field_ref;
            let changed = updated(&certified, |editor| {
                assert!(editor.unsign(approval.expect("an object")));
            });
            let changed = opened(&changed);
            let report = signature_of(&changed, "Author").modifications(&changed);
            assert!(!report.is_unmodified(), "{what}");
            let not_permitted: Vec<_> = report.disallowed().collect();
            assert_eq!(
                done.is_err(),
                !not_permitted.is_empty(),
                "{what}: {not_permitted:?}"
            );
            verifies(&changed, "Author");

            let by = Some("Author".to_owned());
            let is_locked = lock.as_ref().is_some_and(|lock| lock.locks("Approval"));
            match done {
                Err(ClearSignatureError::Locked { by: of }) => {
                    assert!(is_locked && of == by, "{what}");
                    refused.push("locked");
                }
                Err(ClearSignatureError::Certified { by: of }) => {
                    assert!(!is_locked && of == by, "{what}");
                    assert_eq!(level, Some(Certification::NoChanges), "{what}");
                    refused.push("certified");
                }
                Err(other) => panic!("{what}: {other}"),
                Ok(done) => assert_eq!(done.covered_by, ["Author"], "{what}"),
            }
        }
    }
    let of = |kind: &str| refused.iter().filter(|refused| **refused == kind).count();
    assert_eq!((of("locked"), of("certified")), (4 * 3, 3));
}

/// What a signature says for itself is not against its going but for the document's
/// certification, which only the call for that takes away, at any level.
#[cfg(feature = "signing")]
#[test]
fn a_certification_goes_by_its_own_call_alone() {
    let base = form();
    let author = || SigningTarget::Field("Author".to_owned());
    for level in [
        Certification::NoChanges,
        Certification::FormFillAndSigning,
        Certification::FormFillSigningAndAnnotations,
    ] {
        let certified = signed_at(&base, author(), |request| {
            request.certification = Some(level);
            request.field_lock = Some(FieldLock::All);
        });
        assert_eq!(said_of_signatures(&opened(&certified)), (Some(3), true));
        let cleared = updated(&certified, |editor| {
            let refused = clear(editor, "Author");
            assert_eq!(refused, Err(ClearSignatureError::IsCertification(level)));
            clear_certification(editor, "Author").expect("it is the one that certifies");
        });
        let document = opened(&cleared);
        assert_eq!(document.certification(), None, "{level:?}");
        assert!(document.signatures().is_empty(), "nor by the catalog");
        assert_eq!(said_of_signatures(&document), (Some(1), false));
        let before = document.at_revision(document.revision_count() - 1);
        let before = before.expect("the revision that is certified");
        assert_eq!(before.certification(), Some(level));
        verifies(&before, "Author");
    }

    let approved = signed_at(
        &base,
        SigningTarget::Field("Approval".to_owned()),
        |request| request.field_lock = Some(FieldLock::All),
    );
    updated(&approved, |editor| {
        let refused = clear_certification(editor, "Approval");
        let certifies_nothing = ClearSignatureError::IsNoCertification("Approval".to_owned());
        assert_eq!(refused, Err(certifies_nothing));
        clear(editor, "Approval").expect("its own lock goes with it");
    });

    // A signature after it that locks the field is asked, though the certification is not.
    let certified = signed_at(&base, author(), |request| {
        request.certification = Some(Certification::FormFillAndSigning);
    });
    let second = SigningTarget::Field("Second".to_owned());
    let locked = signed_at(&certified, second, |request| {
        request.field_lock = Some(FieldLock::Include(vec!["Author".to_owned()]));
    });
    updated(&locked, |editor| {
        let by = Some("Second".to_owned());
        let refused = clear_certification(editor, "Author");
        assert_eq!(refused, Err(ClearSignatureError::Locked { by }));
        clear(editor, "Second").expect("the certification permits it");
        clear_certification(editor, "Author").expect("nothing locks it now");
    });
}

/// A reset of the form takes out signatures as well (12.7.5.3), and a certification with the
/// one that it is.
#[cfg(feature = "signing")]
#[test]
fn a_reset_takes_a_certification_with_its_signature() {
    let author = SigningTarget::Field("Author".to_owned());
    let certified = signed_at(&form(), author, |request| {
        request.certification = Some(Certification::NoChanges);
    });
    let reset = opened(&updated(&certified, |editor| {
        assert!(editor.reset_form().is_empty());
    }));
    assert!(reset.signatures().is_empty() && reset.certification().is_none());
    assert_eq!(said_of_signatures(&reset), (Some(1), false));
}

#[cfg(feature = "signing")]
#[test]
fn what_has_no_signature_to_clear_is_refused_by_name() {
    let document = opened(&signed(&form(), "Approval"));
    let mut editor = document.editor();
    let untouched = editor.save(&incremental());
    for (field, refusal, said) in [
        (
            "Nobody",
            ClearSignatureError::NoSuchField("Nobody".to_owned()),
            "no field named \"Nobody\"",
        ),
        (
            "Name",
            ClearSignatureError::NotASignatureField("Name".to_owned()),
            "\"Name\" is not a signature field",
        ),
        (
            "Second",
            ClearSignatureError::NotSigned("Second".to_owned()),
            "\"Second\" is not signed",
        ),
    ] {
        assert_eq!(refusal.to_string(), said);
        for call in [clear, clear_certification] {
            assert_eq!(call(&mut editor, field), Err(refusal.clone()));
        }
    }
    assert!(editor.save(&incremental()) == untouched);

    clear(&mut editor, "Approval").expect("it is signed");
    let again = clear(&mut editor, "Approval");
    assert_eq!(
        again,
        Err(ClearSignatureError::NotSigned("Approval".to_owned()))
    );
}

// ---- documents of other producers --------------------------------------------

/// A page of `widgets`, objects 5 and on, and `catalog` in its catalog beside its form.
fn page_of(catalog: &str, objects: &[Vec<u8>], fields: &str) -> Vec<u8> {
    let mut bodies = vec![
        format!(
            "<< /Type /Catalog /Pages 2 0 R {catalog} \
             /AcroForm << /Fields [{fields}] /SigFlags 3 >> >>"
        )
        .into_bytes(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << >> \
             /Contents 4 0 R /Annots [{fields}] >>"
        )
        .into_bytes(),
        stream_object("", b"0.5 g 1 1 9 9 re f"),
    ];
    bodies.extend_from_slice(objects);
    pdf_file(&bodies)
}

/// A field whose own dictionary has the entries of a signature loses those and nothing of what
/// it is; one that is not to be seen loses the look it had, and one that is seen has its ground
/// and its border drawn in the place of every look that showed a seal.
#[test]
fn a_field_of_another_shape_is_cleared() {
    let form_of = |text: &[u8]| {
        let entries = "/Type /XObject /Subtype /Form /BBox [0 0 100 40] /Resources << >>";
        stream_object(entries, text)
    };
    let seal = "/Filter /Adobe.PPKLite /SubFilter /adbe.pkcs7.detached /M (D:20260101) \
                /Name (Ada) /Reason (Because) /ByteRange [0 10 20 30] /Contents <3000> \
                /Prop_Build << /App << /Name /Some >> >>";
    let file = page_of(
        "",
        &[
            format!(
                "<< /Type /Annot /Subtype /Widget /FT /Sig /T (Merged) /TU (Sign here) /F 4 \
                 /Rect [10 10 110 50] /P 3 0 R /AP << /N 8 0 R /R 8 0 R /D 8 0 R >> \
                 /MK << /BG [1 1 0] /BC [0 0 1] >> /BS << /W 2 >> {seal} >>"
            )
            .into_bytes(),
            b"<< /Type /Annot /Subtype /Widget /FT /Sig /T (Unseen) /V 7 0 R /F 132 \
              /Rect [0 0 0 0] /P 3 0 R /AP << /N 8 0 R >> >>"
                .to_vec(),
            format!("<< /Type /Sig {seal} >>").into_bytes(),
            form_of(b"1 0 0 rg 0 0 100 40 re f"),
        ],
        "5 0 R 6 0 R",
    );
    let document = opened(&file);
    let anchors: Vec<Anchor> = document
        .signatures()
        .into_iter()
        .map(|of| of.anchor)
        .collect();
    assert_eq!(anchors, [Anchor::MergedField, Anchor::Field]);

    let cleared = opened(&updated(&file, |editor| {
        for field in ["Merged", "Unseen"] {
            let done = clear(editor, field).expect("nothing is against it");
            assert!(done.covered_by.is_empty());
        }
    }));
    assert!(cleared.signatures().is_empty());
    assert_eq!(said_of_signatures(&cleared).0, Some(1));
    let cos = cleared.cos();
    let merged = cos.get(ObjRef::new(5, 0)).expect("the field");
    let merged = merged.as_dict().expect("a dictionary");
    let mut kept: Vec<String> = merged
        .iter()
        .filter_map(|(key, _)| cos.name_bytes(*key))
        .map(|key| String::from_utf8_lossy(&key).into_owned())
        .collect();
    kept.sort();
    let own = [
        "AP", "BS", "F", "FT", "MK", "P", "Rect", "Subtype", "T", "TU", "Type",
    ];
    assert_eq!(kept, own);
    let drawn = look_of(&cleared, ObjRef::new(5, 0)).expect("a box");
    assert!(
        drawn.contains("1 1 0 rg") && drawn.contains("0 0 1 RG"),
        "{drawn}"
    );
    assert_eq!(look_of(&cleared, ObjRef::new(6, 0)), None);
}

/// What the permissions dictionary has of the signature goes with it, whether it names the
/// object or has a dictionary of its own that says the same; what else is granted there stays.
#[test]
fn only_what_is_of_the_signature_leaves_the_permissions() {
    let certifies = "/Type /Sig /Filter /Adobe.PPKLite /SubFilter /adbe.pkcs7.detached \
                     /ByteRange [0 10 20 30] /Contents <3000> /Reference [<< /Type /SigRef \
                     /TransformMethod /DocMDP /TransformParams << /P 2 >> >>]";
    let field = b"<< /Type /Annot /Subtype /Widget /FT /Sig /T (Author) /V 6 0 R /F 132 \
                  /Rect [0 0 0 0] /P 3 0 R >>";
    let rights = "<< /Type /Sig /Filter /Adobe.PPKLite /ByteRange [0 11 22 33] /Contents <30> >>";
    for named in ["6 0 R".to_owned(), format!("<< {certifies} >>")] {
        let perms = format!("/Perms << /DocMDP {named} /UR3 {rights} >>");
        let objects = [field.to_vec(), format!("<< {certifies} >>").into_bytes()];
        let file = page_of(&perms, &objects, "5 0 R");
        let cleared = opened(&updated(&file, |editor| {
            clear_certification(editor, "Author").expect("it certifies");
        }));
        assert_eq!(cleared.certification(), None);
        let left: Vec<Anchor> = cleared
            .signatures()
            .into_iter()
            .map(|of| of.anchor)
            .collect();
        assert_eq!(left, [Anchor::Permissions("UR3".to_owned())]);
        assert_eq!(said_of_signatures(&cleared), (Some(3), true), "one is left");
    }
}

/// An encrypted document's is cleared as another's is, and the revision that was signed is
/// opened by the same password and verifies.
#[cfg(feature = "signing")]
#[test]
fn a_signature_of_an_encrypted_document_is_cleared() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../testdata/encrypted-aes256.pdf"
    );
    let base = std::fs::read(path).expect("a committed document");
    let unlocked = |bytes: &[u8]| {
        let document = opened(bytes);
        document.authenticate("open-sesame").expect("its password");
        document
    };
    let handed = |bytes: &[u8]| -> Handed<'static> {
        Locked {
            bytes: bytes.to_vec(),
            key: Key::Password("open-sesame"),
        }
        .into()
    };
    let signer = RsaSigner::committed();
    let target = SigningTarget::NewVisibleField {
        name: "Seal".to_owned(),
        page: 0,
        rect: SEAL,
        appearance: SignatureAppearance::new(),
    };
    let mut request = SigningRequest::new(target, &signer);
    request.reserve = 2048;
    request.certification = Some(Certification::NoChanges);
    let signed = unlocked(&base)
        .editor()
        .save_signed(&incremental(), &request);
    let signed = signed.expect("it is signed");
    // It is of the bytes of the file, which nobody has to open for it to verify.
    let shut = opened(&signed);
    let verdicts = shut.verify_signatures(&anchors(), None);
    assert_eq!((verdicts.len(), shut.signatures().len()), (1, 1));
    holds(&verdicts[0]);

    let mut editor = unlocked(&signed).editor();
    clear_certification(&mut editor, "Seal").expect("it certifies");
    let cleared = editor.save(&incremental());
    assert!(cleared.starts_with(&signed));
    let document = rewritten(
        "a locked document, cleared",
        handed(&signed),
        handed(&cleared),
    );
    assert!(document.signatures().is_empty() && document.certification().is_none());
    let before = document.at_revision(document.revision_count() - 1);
    let before = before.expect("the revision that was signed");
    assert_eq!(before.cos().bytes(), signed);
    verifies(&before, "Seal");
}
