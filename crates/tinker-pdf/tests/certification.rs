//! Certified documents, and what later revisions were allowed to do (12.8.2).
//!
//! Every fixture here is produced by this engine's own signing path and then
//! read back by its own analysis, which is the shape ruling 13 leaves and the
//! limit it imposes: what these tests establish is that the writer and the
//! reader agree about `/DocMDP`, not that a third party would agree with
//! either. The corpus cannot help — of its eighteen signatures, none carries a
//! `/DocMDP` reference at all.
//!
//! What makes them worth more than a tautology is that the two halves are
//! written against different things. The writer emits 12.8.2.2's `/Reference`
//! array from a `Certification` enum; the reader classifies objects by walking
//! cross-reference entries and the form tree, and has no idea what the writer
//! intended. A disagreement about which objects a fill touches shows up here.

#![cfg(feature = "signing")]

use std::cell::RefCell;

use tinker_pdf::{
    annotate, Annotation, Certification, Change, Coverage, DigestAlgorithm, Document, Encryption,
    FieldKind, FieldLock, Modification, Modifications, Name, ObjRef, Rect, SignRefused,
    SignatureAppearance, SignatureImage, Signer, SigningRequest, SigningTarget, Touched, WriteMode,
    WriteOptions, XrefEntry,
};

// Every save here is an update of the hand-built form, held to the
// validate-on-save helper as one, over the bytes a reader gets.
mod written_support;
use written_support::{rewritten, Key, Locked};

struct Stub;

impl Signer for Stub {
    fn digest_algorithm(&self) -> DigestAlgorithm {
        DigestAlgorithm::Sha256
    }
    fn sign(&self, digest: &[u8]) -> Result<Vec<u8>, SignRefused> {
        Ok(digest.to_vec())
    }
}

/// Counts how many times it was asked, so a test can prove a save happened.
struct Counting(RefCell<usize>);

impl Signer for Counting {
    fn digest_algorithm(&self) -> DigestAlgorithm {
        DigestAlgorithm::Sha256
    }
    fn sign(&self, digest: &[u8]) -> Result<Vec<u8>, SignRefused> {
        *self.0.borrow_mut() += 1;
        Ok(digest.to_vec())
    }
}

fn incremental() -> WriteOptions {
    WriteOptions {
        mode: WriteMode::Incremental,
        ..Default::default()
    }
}

/// A one-page document with one text field called `Name`.
///
/// Hand-built because `testdata/` carries no form and `DocumentBuilder` has no
/// field API — and because a fixture whose every byte is visible in this file
/// is the right kind for a test about which objects changed.
fn form_document() -> Vec<u8> {
    laid_out(&[
        "<< /Type /Catalog /Pages 2 0 R \
         /AcroForm << /Fields [4 0 R] /DA (/Helv 12 Tf 0 g) >> >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Annots [4 0 R] >>",
        "<< /Type /Annot /Subtype /Widget /FT /Tx /T (Name) /V () \
         /Rect [10 10 200 40] /F 4 /P 3 0 R /DA (/Helv 12 Tf 0 g) >>",
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    ])
}

/// A file of `bodies`, which are numbered from 1, the first of them its catalog.
fn laid_out(bodies: &[&str]) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut section = format!("xref\n0 {}\n0000000000 65535 f \n", bodies.len() + 1);
    for (num, body) in (1..).zip(bodies) {
        section += &format!("{:010} 00000 n \n", out.len());
        out.extend_from_slice(format!("{num} 0 obj\n{body}\nendobj\n").as_bytes());
    }
    let at = out.len();
    let trailer = format!("trailer\n<< /Size {} /Root 1 0 R >>", bodies.len() + 1);
    out.extend_from_slice(format!("{section}{trailer}\nstartxref\n{at}\n%%EOF\n").as_bytes());
    out
}

/// `bytes` with a revision appended by hand: `objects`, of which one with no body is freed, and
/// a trailer that names `root`.
#[track_caller]
fn appended(bytes: &[u8], objects: &[(u32, &str)], root: u32) -> Document {
    let last = String::from_utf8_lossy(bytes);
    let last = last.rsplit("startxref").next().expect("a file has one");
    let last = last
        .split_whitespace()
        .next()
        .expect("where its section is");
    let document = Document::open(bytes.to_vec()).expect("it opens");
    let numbers = document.cos().xref().iter().map(|(num, _)| num);
    let numbers = numbers.chain(objects.iter().map(|(num, _)| *num));
    let size = numbers.max().expect("it has objects") + 1;
    let mut out = bytes.to_vec();
    let mut section = "xref\n0 1\n0000000000 65535 f \n".to_string();
    for (num, body) in objects {
        if body.is_empty() {
            section += &format!("{num} 1\n0000000000 00001 f \n");
            continue;
        }
        section += &format!("{num} 1\n{:010} 00000 n \n", out.len());
        out.extend_from_slice(format!("{num} 0 obj\n{body}\nendobj\n").as_bytes());
    }
    let at = out.len();
    let trailer = format!("trailer\n<< /Size {size} /Root {root} 0 R /Prev {last} >>");
    out.extend_from_slice(format!("{section}{trailer}\nstartxref\n{at}\n%%EOF\n").as_bytes());
    Document::open(out).expect("it opens with a revision more")
}

/// What the one certifying signature of `document` reports.
#[track_caller]
fn report_of(document: &Document) -> Modifications {
    let mut signatures = document.signatures();
    signatures.retain(|signature| signature.certification.is_some());
    assert_eq!(signatures.len(), 1, "one signature certifies");
    signatures[0].modifications(document)
}

/// What `report` says of object `num`.
#[track_caller]
fn of_object(report: &Modifications, num: u32) -> &Modification {
    let found = report.changes.iter().find(|one| one.object.num == num);
    found.unwrap_or_else(|| panic!("object {num} is not among {:?}", report.changes))
}

/// Certifies `bytes` at `level`, optionally locking fields.
#[track_caller]
fn certify(bytes: Vec<u8>, level: Certification, lock: Option<FieldLock>) -> Vec<u8> {
    let signer = Stub;
    let mut request = SigningRequest::new(
        SigningTarget::NewInvisibleField {
            name: "Certification".to_string(),
        },
        &signer,
    );
    request.reserve = 1024;
    request.certification = Some(level);
    request.field_lock = lock;
    let certified = Document::open(bytes.clone())
        .expect("the fixture opens")
        .editor()
        .save_signed(&incremental(), &request)
        .expect("certifying succeeds");
    rewritten(
        &format!("the form, certified at {level:?}"),
        &bytes,
        &certified,
    );
    certified
}

fn only_signature(document: &Document) -> tinker_pdf::Signature {
    let signatures = document.signatures();
    assert_eq!(signatures.len(), 1, "one certifying signature");
    signatures.into_iter().next().expect("one")
}

// ---- what the writer wrote, read back --------------------------------------

#[test]
fn a_certified_document_reports_its_level_and_its_perms_entry() {
    for level in [
        Certification::NoChanges,
        Certification::FormFillAndSigning,
        Certification::FormFillSigningAndAnnotations,
    ] {
        let certified = certify(form_document(), level, None);
        let document = Document::open(certified).expect("reopens");

        assert_eq!(
            document.certification(),
            Some(level),
            "{level:?} must survive the round trip"
        );
        let signature = only_signature(&document);
        assert_eq!(signature.certification, Some(level));
        assert_eq!(signature.coverage, Coverage::WholeFile);
        assert!(
            signature.modifications(&document).is_unmodified(),
            "nothing has happened to it yet"
        );

        // 12.8.4: the catalog's `/Perms /DocMDP` must name the signature, and
        // a second signature reachable only that way would be a duplicate.
        assert_eq!(
            document.signatures().len(),
            1,
            "the /Perms entry is the same object as the field's /V"
        );
    }
}

/// Table 254 gives `/P` a default, 2, and Table 253 has the parameters it is in optional. A
/// level that is stated and is none of the three certifies nothing.
#[test]
fn a_certification_that_states_no_level_is_of_level_two() {
    let certified = certify(form_document(), Certification::NoChanges, None);
    let stated = "/TransformParams << /Type /TransformParams /P 1 /V /1.2 >>";
    let level = |instead: &str| {
        let text = String::from_utf8_lossy(&certified);
        assert_eq!(text.matches(stated).count(), 1);
        let mut out = certified.clone();
        let at = certified
            .windows(stated.len())
            .position(|at| at == stated.as_bytes());
        let at = at.expect("the parameters");
        let instead = format!("{instead:width$}", width = stated.len());
        out[at..at + stated.len()].copy_from_slice(instead.as_bytes());
        let document = Document::open(out).expect("it opens");
        only_signature(&document).certification
    };
    let default = Some(Certification::FormFillAndSigning);
    assert_eq!(level(stated), Some(Certification::NoChanges));
    assert_eq!(level("/TransformParams << /V /1.2 >>"), default);
    assert_eq!(level("/TransformParams << /P null >>"), default);
    assert_eq!(level(""), default);
    assert_eq!(level("/TransformParams << /P 4 >>"), None);
    assert_eq!(level("/TransformParams << /P /1 >>"), None);
}

#[test]
fn a_field_lock_survives_the_round_trip_in_all_three_shapes() {
    for lock in [
        FieldLock::All,
        FieldLock::Include(vec!["Name".to_string()]),
        FieldLock::Exclude(vec!["Name".to_string(), "Other".to_string()]),
    ] {
        let certified = certify(
            form_document(),
            Certification::FormFillAndSigning,
            Some(lock.clone()),
        );
        let document = Document::open(certified).expect("reopens");
        assert_eq!(only_signature(&document).field_lock, Some(lock));
    }
}

// ---- and what later revisions did to it ------------------------------------

/// The milestone's first case: a form fill under level 2 is permitted.
#[test]
fn filling_a_field_under_level_two_is_permitted() {
    let certified = certify(form_document(), Certification::FormFillAndSigning, None);

    let mut editor = Document::open(certified).expect("reopens").editor();
    assert!(
        editor.fill_field("Name", "Ada Lovelace").is_ok(),
        "the field fills"
    );
    let filled = editor.save(&incremental());

    let document = rewritten(
        "filling a field under level two is permitted",
        form_document(),
        filled,
    );
    let signature = only_signature(&document);
    assert_eq!(
        signature.coverage,
        Coverage::Revision { index: 1 },
        "the fill is a revision after the signature"
    );

    let report = signature.modifications(&document);
    assert_eq!(
        report.certification,
        Some(Certification::FormFillAndSigning)
    );
    assert!(!report.is_unmodified(), "the fill changed something");
    let disallowed: Vec<_> = report.disallowed().collect();
    assert!(
        disallowed.is_empty(),
        "level 2 permits a fill; refused {disallowed:?}"
    );
    assert!(
        report.changes.iter().any(|change| matches!(
            &change.what,
            Touched::FormField { name, .. } if name.as_deref() == Some("Name")
        )),
        "and the field itself is among the changes: {:?}",
        report.changes
    );
}

/// The milestone's second case: a page edit under level 1 is not, and the
/// object is named.
#[test]
fn editing_a_page_under_level_one_is_disallowed_and_names_the_object() {
    let certified = certify(form_document(), Certification::NoChanges, None);

    let mut editor = Document::open(certified).expect("reopens").editor();
    assert!(editor.rotate_page(0, 90), "the page rotates");
    let rotated = editor.save(&incremental());

    let document = rewritten(
        "editing a page under level one is disallowed and names the object",
        form_document(),
        rotated,
    );
    let signature = only_signature(&document);
    let report = signature.modifications(&document);

    let disallowed: Vec<_> = report.disallowed().collect();
    assert!(!disallowed.is_empty(), "level 1 permits nothing");
    let page = disallowed
        .iter()
        .find(|change| change.what == Touched::Page)
        .expect("the page is named among the disallowed changes");
    assert_eq!(page.change, Change::Altered);
    assert_eq!(
        page.object.num, 3,
        "and it is object 3, the page, by number"
    );
}

/// The same page edit under level 3, which still refuses it — the levels are
/// about *which* changes, not about how many.
#[test]
fn a_page_edit_is_refused_at_every_level() {
    for level in [
        Certification::NoChanges,
        Certification::FormFillAndSigning,
        Certification::FormFillSigningAndAnnotations,
    ] {
        let certified = certify(form_document(), level, None);
        let mut editor = Document::open(certified).expect("reopens").editor();
        assert!(editor.rotate_page(0, 90));
        let rotated = editor.save(&incremental());

        let document = rewritten(
            "a page edit is refused at every level",
            form_document(),
            rotated,
        );
        let report = only_signature(&document).modifications(&document);
        assert!(
            report
                .disallowed()
                .any(|change| change.what == Touched::Page),
            "{level:?} must not permit a page edit"
        );
    }
}

/// The milestone's third case: a locked field's edit is detected, even at a
/// level that would otherwise permit it.
#[test]
fn filling_a_locked_field_is_disallowed_though_the_level_permits_filling() {
    let certified = certify(
        form_document(),
        Certification::FormFillSigningAndAnnotations,
        Some(FieldLock::Include(vec!["Name".to_string()])),
    );

    let mut editor = Document::open(certified).expect("reopens").editor();
    assert!(editor.fill_field("Name", "Ada Lovelace").is_ok());
    let filled = editor.save(&incremental());

    let document = rewritten(
        "filling a locked field is disallowed though the level permits filling",
        form_document(),
        filled,
    );
    let report = only_signature(&document).modifications(&document);
    let locked: Vec<_> = report
        .disallowed()
        .filter(|change| {
            matches!(&change.what, Touched::FormField { name, .. } if name.as_deref() == Some("Name"))
        })
        .collect();
    assert!(
        !locked.is_empty(),
        "12.8.2.4 overrides 12.8.2.2: {:?}",
        report.changes
    );
}

/// And the same fill with the lock naming a *different* field is permitted,
/// so the previous test is not passing because everything is refused.
#[test]
fn a_lock_on_another_field_leaves_this_one_fillable() {
    let certified = certify(
        form_document(),
        Certification::FormFillAndSigning,
        Some(FieldLock::Include(vec!["SomethingElse".to_string()])),
    );

    let mut editor = Document::open(certified).expect("reopens").editor();
    assert!(editor.fill_field("Name", "Ada Lovelace").is_ok());
    let filled = editor.save(&incremental());

    let document = rewritten(
        "a lock on another field leaves this one fillable",
        form_document(),
        filled,
    );
    let report = only_signature(&document).modifications(&document);
    let disallowed: Vec<_> = report.disallowed().collect();
    assert!(
        disallowed.is_empty(),
        "only the named field is locked; refused {disallowed:?}"
    );
}

/// **A change of a document that nobody has opened is judged by what the file has, and told
/// without its words.** The names of the fields that are locked and the name of the one that
/// was filled in are encrypted, each its own way, so that none is found to be another: what
/// may have been locked was. Whoever has the password is told which field it is, and that the
/// lock left it out.
#[test]
fn a_change_of_a_locked_document_is_judged_without_its_words() {
    let opened = |bytes: Vec<u8>| {
        let document = Document::open(bytes).expect("it opens");
        document.authenticate("open").expect("its password");
        document
    };
    let base = Document::open(form_document()).expect("it opens").editor();
    let base = base.save(&WriteOptions {
        encryption: Some(Encryption {
            user_password: "open".to_owned(),
            owner_password: "own".to_owned(),
            permissions: -1,
            entropy: [7; 48],
        }),
        ..WriteOptions::default()
    });
    let lock = |name: &str| FieldLock::Exclude(vec![name.to_owned()]);
    let target = SigningTarget::NewInvisibleField {
        name: "Certification".to_owned(),
    };
    let mut request = SigningRequest::new(target, &Stub);
    request.reserve = 1024;
    request.certification = Some(Certification::FormFillAndSigning);
    request.field_lock = Some(lock("Name"));
    let certified = opened(base.clone())
        .editor()
        .save_signed(&incremental(), &request);
    let mut editor = opened(certified.expect("it is certified")).editor();
    assert!(editor.fill_field("Name", "Ada Lovelace").is_ok());
    let filled = editor.save(&incremental());
    let handed = |bytes| Locked {
        bytes,
        key: Key::Password("open"),
    };
    rewritten(
        "a locked document, filled in",
        handed(base),
        handed(filled.clone()),
    );

    let document = Document::open(filled).expect("it opens");
    let report = report_of(&document);
    assert_eq!(report.field_lock, Some(lock("")));
    let refused: Vec<&Touched> = report.disallowed().map(|change| &change.what).collect();
    let what = Touched::FormField {
        name: None,
        kind: FieldKind::Text,
    };
    assert!(refused.contains(&&what), "{:?}", report.changes);

    document.authenticate("open").expect("its password");
    let report = report_of(&document);
    assert_eq!(report.field_lock, Some(lock("Name")));
    assert_eq!(report.disallowed().count(), 0, "{:?}", report.changes);
    let what = Touched::FormField {
        name: Some("Name".to_owned()),
        kind: FieldKind::Text,
    };
    assert!(report.changes.iter().any(|change| change.what == what));
}

/// Signing again after a level-2 certification is what level 2 exists to
/// permit, and it is the case with the most moving parts: a second signature
/// adds a field, a widget, a signature dictionary and rewrites the form.
#[test]
fn adding_a_second_signature_under_level_two_is_permitted() {
    let certified = certify(form_document(), Certification::FormFillAndSigning, None);

    let signer = Counting(RefCell::new(0));
    let mut request = SigningRequest::new(
        SigningTarget::NewInvisibleField {
            name: "Approval".to_string(),
        },
        &signer,
    );
    request.reserve = 1024;
    let twice = Document::open(certified)
        .expect("reopens")
        .editor()
        .save_signed(&incremental(), &request)
        .expect("the approval signature");
    rewritten("the form, certified and approved", form_document(), &twice);
    assert_eq!(*signer.0.borrow(), 1, "the signer ran exactly once");

    let document = Document::open(twice).expect("opens");
    let mut signatures = document.signatures();
    signatures.sort_by(|a, b| a.field.cmp(&b.field));
    assert_eq!(signatures.len(), 2);

    let certification = signatures
        .iter()
        .find(|signature| signature.certification.is_some())
        .expect("the certifying signature");
    let report = certification.modifications(&document);
    let disallowed: Vec<_> = report.disallowed().collect();
    assert!(
        disallowed.is_empty(),
        "level 2 permits signing; refused {disallowed:?}"
    );
    assert!(
        report
            .changes
            .iter()
            .any(|change| change.what == Touched::SignatureValue),
        "and the new signature dictionary is among the changes: {:?}",
        report.changes
    );
}

/// A seal's image is an object of its own beside the seal's look, and it is the field's as the
/// look is: signing with one is signing, and a lock on the field is a lock on it.
#[test]
fn what_a_look_is_made_of_is_the_fields() {
    let on_the_seal = Some(FieldLock::Include(vec!["Seal".to_string()]));
    for lock in [None, on_the_seal] {
        let is_locked = lock.is_some();
        let certified = certify(form_document(), Certification::FormFillAndSigning, lock);
        let signer = Stub;
        let mut request = SigningRequest::new(
            SigningTarget::NewVisibleField {
                name: "Seal".to_string(),
                page: 0,
                rect: Rect {
                    x0: 20.0,
                    y0: 60.0,
                    x1: 220.0,
                    y1: 120.0,
                },
                appearance: SignatureAppearance::with_image(SignatureImage::Gray8 {
                    width: 2,
                    height: 2,
                    data: vec![0, 255, 255, 0],
                }),
            },
            &signer,
        );
        request.reserve = 1024;
        request.name = Some("Ada Lovelace".to_string());
        let mut editor = Document::open(certified).expect("reopens").editor();
        let sealed = editor.save_signed(&incremental(), &request);
        let sealed = sealed.expect("the seal");
        let document = rewritten("the form, certified and sealed", form_document(), sealed);

        let report = report_of(&document);
        let is_the_seals = |change: &&Modification| matches!(&change.what, Touched::FormField { name: Some(name), .. } if name == "Seal");
        let seals: Vec<&Modification> = report.changes.iter().filter(is_the_seals).collect();
        let cos = document.cos();
        let is_image = |change: &&&Modification| {
            let object = cos.get(change.object).expect("it is there");
            let dict = object.as_dict().expect("it has a dictionary");
            let kind = cos.resolve_key(dict, cos.intern(b"Subtype")).as_name();
            kind == Some(cos.intern(b"Image"))
        };
        let images: Vec<_> = seals.iter().filter(is_image).collect();
        assert_eq!(images.len(), 1, "{:?}", report.changes);
        assert_eq!(images[0].change, Change::Added);

        let refused: Vec<&Modification> = report.disallowed().collect();
        match is_locked {
            true => assert_eq!(refused, seals, "all that is the seal's"),
            false => assert!(refused.is_empty(), "{refused:?}"),
        }
    }
}

/// A comment is an annotation and what it is drawn as, which the third level permits and the
/// second does not.
#[test]
fn a_comment_goes_with_its_look() {
    for level in [
        Certification::FormFillAndSigning,
        Certification::FormFillSigningAndAnnotations,
    ] {
        let certified = certify(form_document(), level, None);
        let mut editor = Document::open(certified).expect("reopens").editor();
        let comment =
            Annotation::highlight(&[[40.0, 240.0, 90.0, 240.0, 40.0, 220.0, 90.0, 220.0]]);
        annotate::add(&mut editor, 0, &comment).expect("a comment");
        let commented = editor.save(&incremental());
        let document = rewritten(
            "the form, certified and commented",
            form_document(),
            commented,
        );
        let report = report_of(&document);
        let of_it = |change: &&Modification| change.what == Touched::Annotation;
        let of_it: Vec<&Modification> = report.changes.iter().filter(of_it).collect();
        let is_look = |change: &&&Modification| {
            let object = document.cos().get(change.object).expect("it is there");
            object.as_stream().is_some()
        };
        assert_eq!(
            of_it.iter().filter(is_look).count(),
            1,
            "{:?}",
            report.changes
        );
        let refused: Vec<&Modification> = report.disallowed().collect();
        match level {
            Certification::FormFillAndSigning => assert_eq!(refused, of_it),
            _ => assert!(refused.is_empty(), "{refused:?}"),
        }
    }
}

/// **An annotation is whatever a page's `/Annots` leads to** (12.5.2), whether it says that it is
/// one or not, for `/Type` is optional (Table 164), and over however many objects it is led to
/// (7.3.10): the third level permits what is done to it, to what it is drawn as and to what leads
/// to them, and the second to the lists alone.
#[test]
fn what_a_page_leads_to_as_an_annotation_is_one() {
    let square = |says: &str, colour: &str| {
        format!("<< {says} /Subtype /Square /Rect [9 9 99 99] /F 4 /C [{colour}] /AP 7 0 R >>")
    };
    let look = |data: &str| {
        let length = data.len();
        format!(
            "<< /Subtype /Form /BBox [0 0 90 90] /Resources 10 0 R /Length {length} >>\nstream\n\
             {data}\nendstream"
        )
    };
    let (list, one) = ("[4 0 R 5 0 R]", "5 0 R");
    let in_place = format!("[4 0 R {}]", square("", "0 0 1"));
    for says in ["/Type /Annot", "", "/Type /Annotation"] {
        // The page's list, and two objects that may stand between it and the annotation.
        for (annots, eighth, ninth) in [
            (list, "null", "null"),
            ("[4 0 R 8 0 R]", one, "null"),
            ("8 0 R", "9 0 R", list),
            ("8 0 R", "[4 0 R 9 0 R]", one),
            (&in_place, "null", "null"),
        ] {
            let page =
                format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Annots {annots} >>");
            let form = laid_out(&[
                "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] >> >>",
                "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
                &page,
                "<< /Type /Annot /Subtype /Widget /FT /Tx /T (Name) /Rect [10 10 200 40] /F 4 >>",
                &square(says, "0 0 1"),
                &look("0 0 90 90 re f"),
                "<< /N 6 0 R >>",
                eighth,
                ninth,
                "<< /ProcSet [/PDF] >>",
            ]);
            for level in [
                Certification::FormFillAndSigning,
                Certification::FormFillSigningAndAnnotations,
            ] {
                let is_let = level == Certification::FormFillSigningAndAnnotations;
                let certified = certify(form.clone(), level, None);
                let holds = |changes: &[(u32, &str)], lists: &[u32]| {
                    let report = report_of(&appended(&certified, changes, 1));
                    for (num, _) in changes {
                        let expected = match lists.contains(num) {
                            true => (Touched::FormPlumbing, true),
                            false => (Touched::Annotation, is_let),
                        };
                        let found = of_object(&report, *num);
                        let told = format!("{num} of {says}, {annots}, {eighth}, {ninth}");
                        assert_eq!((found.what.clone(), found.permitted), expected, "{told}");
                    }
                };

                // Another colour and another look, with one more, and other resources for both.
                let (another, redrawn) = (look("0 0 80 80 re f"), square(says, "1 0 0"));
                let (looks, own) = ("<< /N 6 0 R /D 90 0 R >>", "<< /ProcSet [/PDF /Text] >>");
                let (another, redrawn) = (another.as_str(), redrawn.as_str());
                let mut changes = vec![(6, another), (7, looks), (10, own), (90, another)];
                if annots != in_place {
                    changes.push((5, redrawn));
                }
                holds(&changes, &[]);

                // The list the other way round, where it is an object.
                let document = Document::open(certified.clone()).expect("it opens");
                for num in [8, 9] {
                    let object = document.cos().get(ObjRef::new(num, 0)).expect("it reads");
                    if let Some(list) = object.as_array() {
                        let list = list.iter().rev().filter_map(|one| one.as_objref());
                        let list: String = list.map(|one| format!("{one} ")).collect();
                        let list = format!("[{list}]");
                        holds(&[(num, list.as_str())], &[num]);
                    }
                }
                // Another annotation in the place of that, where an object leads to it.
                for (num, _) in [(8, eighth), (9, ninth)]
                    .iter()
                    .filter(|(_, was)| *was == one)
                {
                    holds(&[(*num, "91 0 R"), (91, redrawn)], &[]);
                }
            }
        }
    }
}

/// What is there when a document is signed is what the signed revision has it be. A later one
/// that has a field draw a page's content, and then writes that again, has changed the page.
#[test]
fn a_later_revision_is_not_believed_about_what_was_signed() {
    let blue = "<< /Length 25 >>\nstream\n0 0 1 rg 10 60 80 80 re f \nendstream";
    let form = laid_out(&[
        "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] >> >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Annots [4 0 R] /Contents 5 0 R >>",
        "<< /Type /Annot /Subtype /Widget /FT /Tx /T (Name) /Rect [10 10 200 40] /F 4 >>",
        blue,
    ]);
    let certified = certify(form, Certification::FormFillSigningAndAnnotations, None);
    let widget = |look: u32| {
        format!(
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (Name) /Rect [10 10 200 40] /F 4 \
             /V (Ada) /AP << /N {look} 0 R >> >>"
        )
    };
    let look = "<< /Subtype /Form /BBox [0 0 190 30] /Length 0 >>\nstream\n\nendstream";

    // A look of its own is what a fill writes, and it is no matter what is free to be one.
    let filled = appended(&certified, &[(4, &widget(90)), (90, look)], 1);
    let report = report_of(&filled);
    assert_eq!(report.changes.len(), 2, "{:?}", report.changes);
    assert_eq!(report.disallowed().count(), 0, "{:?}", report.changes);
    assert_eq!(of_object(&report, 4).change, Change::Altered);
    assert_eq!(of_object(&report, 90).change, Change::Added);

    let drawn = appended(&certified, &[(4, &widget(5)), (5, look)], 1);
    let report = report_of(&drawn);
    assert!(of_object(&report, 4).permitted);
    let content = Modification {
        object: ObjRef::new(5, 0),
        change: Change::Altered,
        what: Touched::Other,
        permitted: false,
    };
    assert_eq!(of_object(&report, 5), &content);

    // And what is no longer there was what it was signed as.
    let gone = appended(&certified, &[(5, "")], 1);
    let change = Change::Removed;
    assert_eq!(
        of_object(&report_of(&gone), 5),
        &Modification { change, ..content }
    );
}

/// The catalog is the object that the trailer names (7.5.5). A revision of nothing but a trailer
/// can have another of the objects that were signed be it, and the document is another then.
#[test]
fn a_trailer_that_names_another_catalog_changes_the_document() {
    let form = |second: &str| {
        laid_out(&[
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [4 0 R] >> >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Annots [4 0 R] >>",
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (Name) /Rect [10 10 200 40] /F 4 >>",
            second,
            "<< /Type /Pages /Kids [7 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 6 0 R /MediaBox [0 0 900 900] >>",
        ])
    };
    // The second has the signature, under the numbers that signing gives it.
    let certified = certify(form("null"), Certification::FormFillAndSigning, None);
    let signature = only_signature(&Document::open(certified).expect("it opens"));
    let field = signature.field_ref.expect("its field");
    let value = signature.value_ref.expect("its dictionary");
    let certified = certify(
        form(&format!(
            "<< /Type /Catalog /Pages 6 0 R /AcroForm << /Fields [4 0 R {field}] >> \
             /Perms << /DocMDP {value} >> >>"
        )),
        Certification::FormFillAndSigning,
        None,
    );

    let same = appended(&certified, &[], 1);
    assert!(report_of(&same).is_unmodified());

    let another = appended(&certified, &[], 5);
    let report = report_of(&another);
    let catalog = Modification {
        object: ObjRef::new(5, 0),
        change: Change::Altered,
        what: Touched::Catalog,
        permitted: false,
    };
    assert_eq!(report.changes, [catalog]);
}

/// What a signature permits is what it said when it was made. A later revision can write its
/// dictionary again, to have it say more or to name another array that does, or can add one that
/// states the bytes of the first: nothing is permitted by any of these.
#[test]
fn a_later_revision_does_not_say_what_a_signature_permits() {
    let certified = certify(form_document(), Certification::NoChanges, None);
    let document = Document::open(certified.clone()).expect("it opens");
    let signature = only_signature(&document);
    let own = signature.value_ref.expect("its dictionary").num;
    let field = signature.field_ref.expect("its field").num;
    let [start, end] = [signature.spans[0].end, signature.spans[1].start];
    let stated = |rest: &str| {
        let value = "00".repeat(8);
        format!(
            "<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /adbe.pkcs7.detached \
             /ByteRange [0 {start} {end} {}] /Contents <{value}> {rest} >>",
            signature.spans[1].end - end
        )
    };
    let another = "<< /Type /Annot /Subtype /Square /Rect [9 9 99 99] /C [1 0 0] >>";
    let page = "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] \
                /Annots [4 0 R {field} 0 R 90 0 R] >>";
    let page = page.replace("{field}", &field.to_string());
    let level = "/Reference [<< /TransformMethod /DocMDP /TransformParams << /P 3 >> >>]";

    for rest in [level, "", "/Reference 91 0 R"] {
        let changed = [
            (3, page.as_str()),
            (own, &stated(rest)),
            (90, another),
            (
                91,
                "[<< /TransformMethod /DocMDP /TransformParams << /P 3 >> >>]",
            ),
        ];
        let document = appended(&certified, &changed, 1);
        let signatures = document.signatures();
        let its = |of: &&tinker_pdf::Signature| of.value_ref.is_some_and(|at| at.num == own);
        let signature = signatures.iter().find(its).expect("it is there");
        assert_ne!(signature.certification, Some(Certification::NoChanges));
        let report = signature.modifications(&document);
        assert_eq!(report.certification, Some(Certification::NoChanges));
        let refused: Vec<u32> = report
            .disallowed()
            .map(|change| change.object.num)
            .collect();
        assert_eq!(refused, [3, own, 90, 91], "{rest}");
    }

    // A dictionary that was not there says of nothing that it was signed, and is no signature.
    let widget = "<< /Type /Annot /Subtype /Widget /FT /Sig /T (Certification) /V 92 0 R \
                  /Rect [0 0 0 0] /F 132 /P 3 0 R >>";
    let changed = [(field, widget), (92, &stated(level))];
    let document = appended(&certified, &changed, 1);
    let signatures = document.signatures();
    let its = |of: &&tinker_pdf::Signature| of.value_ref.is_some_and(|at| at.num == 92);
    let signature = signatures.iter().find(its).expect("it is read as one");
    let report = signature.modifications(&document);
    assert_eq!(report.certification, None, "none that was made with it");
    let refused: Vec<u32> = report
        .disallowed()
        .map(|change| change.object.num)
        .collect();
    assert_eq!(refused, [92]);
}

/// 7.5.7: an object is where its object stream is, and is written again when that is, with no
/// entry of its own that says so. What a save adds to store objects in says nothing itself.
#[test]
fn an_object_stream_is_what_is_in_it() {
    let packed = Document::open(form_document()).expect("it opens").editor();
    let packed = packed.save(&WriteOptions {
        object_streams: true,
        ..Default::default()
    });
    let packed = rewritten("the form, in an object stream", form_document(), packed);
    let certified = certify(
        packed.cos().bytes().to_vec(),
        Certification::FormFillAndSigning,
        None,
    );

    // The update states its places in a stream, as the file it goes on from does.
    let mut editor = Document::open(certified.clone()).expect("reopens").editor();
    assert!(editor.fill_field("Name", "Ada Lovelace").is_ok());
    let filled = editor.save(&incremental());
    let filled = rewritten("the packed form, filled", form_document(), filled);
    let report = report_of(&filled);
    assert!(!report.is_unmodified());
    assert_eq!(report.disallowed().count(), 0, "{:?}", report.changes);

    let certified = Document::open(certified).expect("it opens");
    let cos = certified.cos();
    let kids = cos.intern(b"Kids");
    let packed = cos.xref().iter().find_map(|(num, entry)| {
        let XrefEntry::InStream { stream_num, .. } = entry else {
            return None;
        };
        let object = cos.get(ObjRef::new(num, 0)).ok()?;
        object.as_dict()?.get(kids).map(|_| (num, stream_num))
    });
    let (pages, stream_num) = packed.expect("the page tree is in an object stream");
    let store = ObjRef::new(stream_num, 0);
    let object = cos.get(store).expect("the object stream");
    let dict = object.as_dict().expect("its dictionary");
    let number = |key: &[u8]| cos.resolve_key(dict, cos.intern(key)).as_int();
    let (count, first) = (number(b"N").expect("/N"), number(b"First").expect("/First"));
    let data = cos.stream_decoded(store).expect("its objects");
    let data = String::from_utf8(data.to_vec()).expect("they are text");
    assert_eq!(data.matches("/Count 1").count(), 1);
    let data = data.replace("/Count 1", "/Count 9");
    let body = format!(
        "<< /Type /ObjStm /N {count} /First {first} /Length {} >>\nstream\n{data}\nendstream",
        data.len()
    );
    let root = cos.trailer().get_ref(Name::ROOT).expect("its catalog");
    let changed = appended(cos.bytes(), &[(stream_num, &body)], root.num);
    let report = report_of(&changed);
    let pages = of_object(&report, pages);
    assert_eq!(pages.change, Change::Altered);
    assert_eq!(pages.what, Touched::Other);
    assert!(!pages.permitted);
}

/// **The blind spot, measured rather than claimed.**
///
/// `confine` narrows a page whose only changed key is `/Annots` to plumbing,
/// because otherwise every legitimate countersignature would report itself as
/// a page edit. The cost is that it cannot see *inside* `/Annots`: an
/// annotation removed and an annotation added look identical to it.
///
/// So under level 2 — which does not permit annotation changes — emptying the
/// page's `/Annots` is reported as permitted. That is wrong, it is a
/// consequence of object granularity rather than an oversight, and this test
/// exists so the day it stops being true is a failing test rather than a
/// silent improvement nobody noticed. It also fails if `confine` is ever
/// widened, which is the direction that would matter.
#[test]
fn emptying_the_annotation_list_is_not_caught_and_this_is_the_limit() {
    let certified = certify(form_document(), Certification::FormFillAndSigning, None);

    let mut editor = Document::open(certified).expect("reopens").editor();
    let page = *editor.page_refs().first().expect("a page");
    let annots = editor.intern(b"Annots");
    let Some(tinker_pdf::Object::Dict(mut dict)) = editor.get(page) else {
        panic!("the page is a dictionary");
    };
    dict.insert(annots, tinker_pdf::Object::Array(Vec::new()));
    editor.put(page, tinker_pdf::Object::Dict(dict));
    let stripped = editor.save(&incremental());

    let document = rewritten(
        "emptying the annotation list is not caught and this is the limit",
        form_document(),
        stripped,
    );
    let report = only_signature(&document).modifications(&document);
    let page_change = report
        .changes
        .iter()
        .find(|change| change.object.num == page.num)
        .expect("the page is reported as changed");

    assert_eq!(
        page_change.what,
        Touched::FormPlumbing,
        "the change is confined to /Annots, so it reads as plumbing"
    );
    assert!(
        page_change.permitted,
        "and level 2 permits plumbing — which is the limit this test records"
    );
}

/// An uncertified signature restricts nothing, so the same page edit that
/// level 1 refuses is reported and permitted.
#[test]
fn an_uncertified_signature_reports_changes_without_refusing_them() {
    let signer = Stub;
    let mut request = SigningRequest::new(
        SigningTarget::NewInvisibleField {
            name: "Approval".to_string(),
        },
        &signer,
    );
    request.reserve = 1024;
    let signed = Document::open(form_document())
        .expect("opens")
        .editor()
        .save_signed(&incremental(), &request)
        .expect("signing");
    rewritten("the form, signed", form_document(), &signed);

    let mut editor = Document::open(signed).expect("reopens").editor();
    assert!(editor.rotate_page(0, 90));
    let rotated = editor.save(&incremental());

    let document = rewritten(
        "an uncertified signature reports changes without refusing them",
        form_document(),
        rotated,
    );
    let report = only_signature(&document).modifications(&document);
    assert_eq!(report.certification, None);
    assert!(!report.is_unmodified(), "the change is still reported");
    assert_eq!(
        report.disallowed().count(),
        0,
        "a signature that certifies nothing forbids nothing"
    );
}

// ---- what signatures are validated by later ----------------------------------------

use tinker_pdf::{inspect, Object, TimestampRequest, Timestamper, ValidationData};

impl Timestamper for Stub {
    fn digest_algorithm(&self) -> DigestAlgorithm {
        DigestAlgorithm::Sha256
    }
    fn timestamp(&self, digest: &[u8]) -> Result<Vec<u8>, SignRefused> {
        Ok(digest.to_vec())
    }
}

const LEVELS: [Certification; 3] = [
    Certification::NoChanges,
    Certification::FormFillAndSigning,
    Certification::FormFillSigningAndAnnotations,
];

/// The form, certified at `level` with every field locked.
fn locked(level: Certification) -> Vec<u8> {
    certify(form_document(), level, Some(FieldLock::All))
}

/// `bytes` with a security store that has `certificate` for its one signature, or for more.
#[track_caller]
fn stored(bytes: &[u8], certificate: &[u8]) -> Vec<u8> {
    let document = Document::open(bytes.to_vec()).expect("it opens");
    let mut data = ValidationData::new();
    data.certificates = vec![certificate.to_vec()];
    data.crls = vec![b"a list".to_vec()];
    data.signatures = vec![document.signatures()[0].contents.clone()];
    let mut editor = document.editor();
    assert!(editor.add_validation_data(&data));
    let saved = editor.save(&incremental());
    rewritten("a security store", bytes, &saved);
    saved
}

/// A content stream that draws `drawn`, in the file's words.
fn content(drawn: &str) -> String {
    format!("<< /Length {} >>\nstream\n{drawn}\nendstream", drawn.len())
}

/// The objects of which `report` says that they may not be so.
fn refused(report: &Modifications) -> Vec<(u32, &Touched)> {
    let refused = report.disallowed();
    refused.map(|one| (one.object.num, &one.what)).collect()
}

/// The dictionary that `object` of `document` is, in the file's words, with `more` in it.
fn with_more(document: &Document, object: ObjRef, more: &str) -> String {
    let dict = document.cos().get(object).expect("it is there");
    let dict = dict.as_dict().expect("a dictionary").clone();
    let text = inspect::spelled(document, &Object::Dict(dict));
    text.replacen("<<", &format!("<< {more} "), 1)
}

/// Adding a document security store "shall not be considered as changes to the document" (ISO
/// 32000-2 Table 236, as the approved erratum 131 has it), nor is adding to the one there is: no
/// level forbids it, and no lock.
#[test]
fn a_security_store_added_later_is_no_change_at_any_level() {
    for level in LEVELS {
        let once = stored(&locked(level), b"one");
        let twice = stored(&once, b"two");
        for bytes in [once, twice] {
            let document = Document::open(bytes).expect("it opens");
            let report = report_of(&document);
            let of_it = |one: &&Modification| one.what == Touched::ValidationData;
            assert!(
                report.changes.iter().filter(of_it).count() >= 4,
                "{report:?}"
            );
            assert_eq!(refused(&report), [], "{level:?}");
            let catalog = document
                .cos()
                .trailer()
                .get_ref(Name::ROOT)
                .expect("a catalog");
            let catalog = of_object(&report, catalog.num);
            assert_eq!((catalog.change, catalog.permitted), (Change::Altered, true));
        }
    }
}

/// What is more than adding a store is what it is: a store that loses something, another entry of
/// the catalog, an extension that is not the store's, an object that was signed as a page
/// and is written again, whatever store has it now, and one that a page names and that was missing.
#[test]
fn a_store_that_loses_something_or_hides_something_is_a_change() {
    let level = Certification::FormFillSigningAndAnnotations;
    // A store that was there when the document was certified.
    let signed = certify(stored(&form_document_signed(), b"one"), level, None);
    let document = Document::open(signed.clone()).expect("it opens");
    let catalog = document.cos().catalog().expect("a catalog");
    let store = catalog
        .get_ref(document.cos().intern(b"DSS"))
        .expect("a store");
    let root = document
        .cos()
        .trailer()
        .get_ref(Name::ROOT)
        .expect("a catalog");
    for body in ["<< /Type /DSS >>", ""] {
        let less = appended(&signed, &[(store.num, body)], root.num);
        assert!(
            !of_object(&report_of(&less), store.num).permitted,
            "{body:?}"
        );
    }

    let certified = certify(form_document(), level, None);
    let first = Document::open(certified.clone()).expect("it opens");
    let root = first
        .cos()
        .trailer()
        .get_ref(Name::ROOT)
        .expect("a catalog");
    let has = |more: &str| with_more(&first, root, more);
    for (more, is_permitted) in [
        ("/DSS << /Certs [] >>", true),
        ("/DSS << /Certs [] >> /Lang (de)", false),
        (
            "/DSS 9 /Extensions << /ESIC << /BaseVersion /1.7 /ExtensionLevel 5 >> >>",
            true,
        ),
        (
            "/DSS 9 /Extensions << /ACME << /BaseVersion /1.7 /ExtensionLevel 1 >> >>",
            false,
        ),
        (
            "/Extensions << /ESIC << /BaseVersion /1.7 /ExtensionLevel 5 >> >>",
            false,
        ),
    ] {
        let changed = appended(&certified, &[(root.num, &has(more))], root.num);
        let report = report_of(&changed);
        assert_eq!(
            of_object(&report, root.num).permitted,
            is_permitted,
            "{more}"
        );
    }
    let page = "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Rotate 90 >>";
    let catalog = has("/DSS << /Certs [3 0 R] >>");
    let hidden = appended(&certified, &[(3, page), (root.num, &catalog)], root.num);
    let report = report_of(&hidden);
    assert!(
        !of_object(&report, 3).permitted,
        "it was a page when it was signed"
    );

    let awaiting = laid_out(&[
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Contents 60 0 R >>",
    ]);
    let certified = certify(awaiting, Certification::NoChanges, None);
    let first = Document::open(certified.clone()).expect("it opens");
    let root = first
        .cos()
        .trailer()
        .get_ref(Name::ROOT)
        .expect("a catalog");
    let catalog = with_more(&first, root, "/DSS << /Certs [60 0 R 61 0 R] >>");
    let over = content("0 0 300 300 re f");
    let objects = [(60, over.as_str()), (61, &over), (root.num, &catalog)];
    let report = report_of(&appended(&certified, &objects, root.num));
    let is_permitted = [60, 61, root.num].map(|num| of_object(&report, num).permitted);
    assert_eq!(
        is_permitted,
        [false, true, true],
        "the page draws the first"
    );
}

/// The form with an ordinary signature, which certifies nothing.
fn form_document_signed() -> Vec<u8> {
    let target = SigningTarget::NewInvisibleField {
        name: "First".to_string(),
    };
    let mut request = SigningRequest::new(target, &Stub);
    request.reserve = 1024;
    let document = Document::open(form_document()).expect("it opens");
    let signed = document.editor().save_signed(&incremental(), &request);
    signed.expect("it is signed")
}

/// A document timestamp (12.8.5) is no change either, with the field that it is in and what lists
/// that, whether a store comes with it or not. A field that is filled in with it is one, and so
/// are a timestamp that is drawn and a signature that is none, where nothing may change.
#[test]
fn a_document_timestamp_is_no_change_at_any_level() {
    let stamped = |bytes: &[u8], edit: &dyn Fn(&mut tinker_pdf::DocumentEditor)| {
        let target = SigningTarget::NewInvisibleField {
            name: "Timestamp".to_string(),
        };
        let mut request = TimestampRequest::new(target, &Stub);
        request.reserve = 1024;
        let document = Document::open(bytes.to_vec()).expect("it opens");
        let mut editor = document.editor();
        edit(&mut editor);
        let saved = editor.save_timestamped(&incremental(), &request);
        rewritten("a timestamp", bytes, saved.expect("it is stamped"))
    };
    for level in LEVELS {
        for bytes in [locked(level), stored(&locked(level), b"one")] {
            let report = report_of(&stamped(&bytes, &|_| {}));
            let fields = report.changes.iter().filter(|one| {
                let is_a_field = matches!(one.what, Touched::FormField { .. });
                is_a_field && one.change == Change::Added
            });
            assert_eq!(fields.count(), 1, "{report:?}");
            assert_eq!(refused(&report), [], "{level:?}");
        }
    }

    let locked = locked(Certification::NoChanges);
    let filled = stamped(&locked, &|editor| {
        editor.fill_field("Name", "Ada").expect("it is filled in");
    });
    let report = report_of(&filled);
    assert!(!of_object(&report, 4).permitted, "{report:?}");

    // One that is drawn over the page, and one that has a script run as the page is opened.
    let stamp =
        "<< /Type /DocTimeStamp /SubFilter /ETSI.RFC3161 /ByteRange [0 1 2 3] /Contents <00> >>";
    let document = Document::open(locked.clone()).expect("it opens");
    let root = document
        .cos()
        .trailer()
        .get_ref(Name::ROOT)
        .expect("a catalog");
    let mut catalog = with_more(&document, root, "");
    let fields = catalog.find("/Fields").expect("a form");
    let list = catalog[fields..].find('[').expect("its fields");
    catalog.insert_str(fields + list + 1, "50 0 R ");
    for (rect, does, is_permitted) in [
        ("[0 0 0 0]", "", true),
        ("[0 0 300 300]", "/AP << /N 52 0 R >>", false),
        ("[0 0 300 300]", "/MK << /BG [1 1 1] >>", false),
        (
            "[0 0 0 0]",
            "/AA << /PO << /S /JavaScript /JS (app.beep\\(0\\);) >> >>",
            false,
        ),
    ] {
        let widget = format!(
            "<< /Type /Annot /Subtype /Widget /FT /Sig /T (Stamp) /V 51 0 R /F 132 /Rect {rect} {does} >>"
        );
        let look =
            "<< /Type /XObject /Subtype /Form /BBox [0 0 9 9] /Length 0 >>\nstream\n\nendstream";
        let objects = [
            (50, widget.as_str()),
            (51, stamp),
            (52, look),
            (root.num, &catalog),
        ];
        let report = report_of(&appended(&locked, &objects, root.num));
        assert_eq!(of_object(&report, 50).permitted, is_permitted, "{does}");
    }

    let mut request = SigningRequest::new(
        SigningTarget::NewInvisibleField {
            name: "Second".to_string(),
        },
        &Stub,
    );
    request.reserve = 1024;
    let signed = document.editor().save_signed(&incremental(), &request);
    let signed = Document::open(signed.expect("it is signed")).expect("it opens");
    assert!(
        !refused(&report_of(&signed)).is_empty(),
        "a signature is a change"
    );
}

// ---- pages made of templates -----------------------------------------------------

/// What the template and the pages made of it draw, `/X1` being a form.
const SLIP: &str = "BT /F1 12 Tf 20 60 Td (A slip) Tj ET /X1 Do";

/// The form that the template draws, whose text is in the font `font`.
fn slip_form(font: u32) -> String {
    let drawn = "BT /F1 8 Tf 2 2 Td (No.) Tj ET";
    format!(
        "<< /Type /XObject /Subtype /Form /BBox [0 0 50 20] \
         /Resources << /Font << /F1 {font} 0 R >> >> /Length {} >>\nstream\n{drawn}\nendstream",
        drawn.len()
    )
}

/// [`form_document`] with a hidden page template, `SLIP`, that has a field and a note on it.
fn with_a_template() -> Vec<u8> {
    let (slip, form) = (content(SLIP), slip_form(5));
    laid_out(&[
        "<< /Type /Catalog /Pages 2 0 R /Names << /Templates << /Names [(SLIP) 6 0 R] >> >> \
         /AcroForm << /Fields [4 0 R 8 0 R] /DA (/Helv 12 Tf 0 g) >> >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Annots [4 0 R] >>",
        "<< /Type /Annot /Subtype /Widget /FT /Tx /T (Name) /V () \
         /Rect [10 10 200 40] /F 4 /P 3 0 R /DA (/Helv 12 Tf 0 g) >>",
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
        "<< /Type /Template /MediaBox [0 0 200 100] /Resources << /Font << /F1 5 0 R >> \
         /XObject << /X1 10 0 R >> >> /Contents 7 0 R /Annots [8 0 R 9 0 R] >>",
        &slip,
        "<< /Type /Annot /Subtype /Widget /FT /Tx /T (Item) /V () \
         /Rect [10 10 90 30] /F 4 /P 6 0 R /DA (/Helv 12 Tf 0 g) >>",
        "<< /Type /Annot /Subtype /Text /Rect [150 70 170 90] /F 4 /P 6 0 R /Contents (Tear off) >>",
        &form,
    ])
}

/// Instantiating a page template is what Table 254 has levels 2 and 3 permit: the page, its
/// copies of the note and of the field, which is filled in at once, and the tree that has the
/// page. Level 1 permits none of it.
#[test]
fn a_page_made_of_a_template_is_permitted_at_levels_two_and_three() {
    for level in LEVELS {
        let certified = certify(with_a_template(), level, None);
        let document = Document::open(certified.clone()).expect("it opens");
        let mut editor = document.editor();
        for index in [1, 0] {
            let made = editor.spawn_page(b"SLIP", index).expect("a page");
            assert!(!made.prefix.is_empty());
        }
        let fields = editor.fields().into_iter();
        let mut fields = fields.filter(|field| field.name.ends_with(".Item"));
        let field = fields.next().expect("a field of the page").name;
        editor.fill_field(&field, "One").expect("it is filled in");
        let saved = editor.save(&incremental());
        let saved = rewritten("two pages of a template", &certified, &saved);
        assert_eq!(saved.page_count(), 3);
        let report = report_of(&saved);
        let made = |change: Change| {
            let made = report.changes.iter();
            let made = made.filter(|one| one.what == Touched::TemplateInstance);
            made.filter(|one| one.change == change).count()
        };
        // Two pages and two notes, and what the notes are drawn as; and the tree.
        assert!(made(Change::Added) >= 4, "{report:?}");
        assert!(made(Change::Altered) >= 1, "{report:?}");
        if level == Certification::NoChanges {
            assert!(refused(&report).len() >= 5, "{report:?}");
        } else {
            assert_eq!(refused(&report), [], "{level:?}");
        }
    }
}

/// A page is one of a template by being drawn as that is, where every other page is as it was: what
/// it says of itself is not enough.
#[test]
fn a_page_that_only_says_that_it_is_of_a_template_is_added() {
    let resources = "/Resources << /Font << /F1 5 0 R >> /XObject << /X1 10 0 R >> >>";
    let page = |says: &str| format!("<< /Type /Page /Parent 2 0 R {says} >>");
    let of_it = format!("/TemplateInstantiated /SLIP /MediaBox [0 0 200 100] {resources}");
    let (whole, other) = (
        format!("{of_it} /Contents 7 0 R"),
        format!("{of_it} /Contents 21 0 R"),
    );
    let nodes = |kids: &str, count: u32, more: &str| {
        format!("<< /Type /Pages /Kids [{kids}] /Count {count} {more} >>")
    };
    let behind = nodes("3 0 R 20 0 R", 2, "");
    let (same, over) = (content(SLIP), content("0 0 200 100 re f"));
    let nothing = "null".to_owned();
    let annotated = format!("{whole} /Annots [22 0 R]");
    let note = "<< /Type /Annot /Subtype /Text /Rect [150 70 170 90] /F 4 /P 20 0 R /Contents (Tear off) >>";
    let own = "<< /Type /Annot /Subtype /Square /Rect [0 0 200 100] /IC [1 1 1] /F 4 /P 20 0 R >>";
    let sized = whole.replace("[0 0 200 100]", "[0 0 400 400]");
    let named = whole.replace("/SLIP", "/OTHER");
    let grouped = format!("{whole} /Group << /S /Transparency /CS /DeviceCMYK >>");
    let acting = format!("{whole} /AA << /O << /S /JavaScript /JS (app.beep\\(0\\);) >> >>");
    // A form of its own that is a copy of the template's, but for the font that it names.
    let formed = whole.replace("/X1 10 0 R", "/X1 21 0 R");
    let form = slip_form(22);
    let font = "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned();
    let another = font.replace("Helvetica", "Courier");
    // The page, the tree, what is new beside them, and whether each of the two may be so.
    type Case<'c> = (&'c str, String, String, [&'c String; 2], [bool; 2]);
    let cases: [Case<'_>; 16] = [
        (
            "as it is",
            page(&whole),
            behind.clone(),
            [&nothing, &nothing],
            [true, true],
        ),
        (
            "before",
            page(&whole),
            nodes("20 0 R 3 0 R", 2, ""),
            [&nothing, &nothing],
            [true, true],
        ),
        (
            "by a copy",
            page(&other),
            behind.clone(),
            [&same, &nothing],
            [true, true],
        ),
        (
            "drawn over",
            page(&other),
            behind.clone(),
            [&over, &nothing],
            [false, false],
        ),
        (
            "with a copy of its form",
            page(&formed),
            behind.clone(),
            [&form, &font],
            [true, true],
        ),
        (
            "with another font in its form",
            page(&formed),
            behind.clone(),
            [&form, &another],
            [false, false],
        ),
        (
            "of another size",
            page(&sized),
            behind.clone(),
            [&nothing, &nothing],
            [false, false],
        ),
        (
            "of no template",
            page(&named),
            behind.clone(),
            [&nothing, &nothing],
            [false, false],
        ),
        (
            "of its own group",
            page(&grouped),
            behind.clone(),
            [&nothing, &nothing],
            [false, false],
        ),
        (
            "with a script",
            page(&acting),
            behind.clone(),
            [&nothing, &nothing],
            [false, false],
        ),
        (
            "for another",
            page(&whole),
            nodes("20 0 R", 1, ""),
            [&nothing, &nothing],
            [true, false],
        ),
        (
            "in its place",
            page(&whole),
            nodes("3 0 R 20 0 R 3 0 R", 3, ""),
            [&nothing, &nothing],
            [true, false],
        ),
        (
            "turning all",
            page(&whole),
            nodes("3 0 R 20 0 R", 2, "/Rotate 90"),
            [&nothing, &nothing],
            [false, false],
        ),
        (
            "sizing none",
            page(&whole),
            nodes("3 0 R 20 0 R", 2, "/MediaBox [0 0 9 9]"),
            [&nothing, &nothing],
            [true, true],
        ),
        (
            "with its note",
            page(&annotated),
            behind.clone(),
            [&nothing, &note.to_owned()],
            [true, true],
        ),
        (
            "with another",
            page(&annotated),
            behind,
            [&nothing, &own.to_owned()],
            [true, true],
        ),
    ];
    for level in [LEVELS[1], LEVELS[2]] {
        let certified = certify(with_a_template(), level, None);
        for (label, page, nodes, [drawn, note], [may_be, may_have_it]) in &cases {
            let objects = [(20, page.as_str()), (2, nodes), (21, drawn), (22, note)];
            let changed = appended(&certified, &objects, 1);
            let report = report_of(&changed);
            let label = format!("{label}, {level:?}");
            assert_eq!(of_object(&report, 20).permitted, *may_be, "{label}");
            assert_eq!(of_object(&report, 2).permitted, *may_have_it, "{label}");
            if note.contains("/Annot") {
                let is_a_copy = note.contains("Tear off");
                let may_be = is_a_copy || level == LEVELS[2];
                assert_eq!(of_object(&report, 22).permitted, may_be, "{label}");
            }
        }
    }
    // One that a later revision put into the document itself.
    let certified = certify(with_a_template(), LEVELS[1], None);
    let first = Document::open(certified.clone()).expect("it opens");
    let root = first
        .cos()
        .trailer()
        .get_ref(Name::ROOT)
        .expect("a catalog");
    let catalog = with_more(&first, root, "").replace("(SLIP)", "(SLIP) 23 0 R (SLOP)");
    let template =
        format!("<< /Type /Template /MediaBox [0 0 200 100] {resources} /Contents 21 0 R >>");
    let (page, over) = (page(&other), content("0 0 200 100 re f"));
    let nodes = nodes("3 0 R 20 0 R", 2, "");
    let objects = [
        (20, page.as_str()),
        (2, &nodes),
        (21, &over),
        (23, &template),
        (root.num, &catalog),
    ];
    let report = report_of(&appended(&certified, &objects, root.num));
    for number in [20, 2, 21, 23, root.num] {
        assert!(!of_object(&report, number).permitted, "{number}");
    }
}
