//! The generation of an object (7.3.10): one for its header, its row and every reference
//! to it, whichever a document that replaced some of its objects has them at (7.5.4).

mod written_support;

use std::sync::Arc;

use tinker_pdf_cos::{
    metadata, pages, CosDocument, Dict, DocumentEditor, LadderLevel, Name, ObjRef, Object,
    ObjectSyntax, PdfString, WriteMode, WriteOptions, XrefEntry,
};
#[cfg(feature = "signing")]
use tinker_pdf_cos::{
    Certification, DigestAlgorithm, SignRefused, Signer, SigningRequest, SigningTarget,
};
use tinker_pdf_crypto::md5::md5;
use tinker_pdf_crypto::rc4::rc4;
use written_support::{rewritten, Key, Locked};

/// Table 20's padding, which is the password where there is none (7.6.4.3).
const PAD: [u8; 32] = [
    0x28, 0xBF, 0x4E, 0x5E, 0x4E, 0x75, 0x8A, 0x41, 0x64, 0x00, 0x4E, 0x56, 0xFF, 0xFA, 0x01, 0x08,
    0x2E, 0x2E, 0x00, 0xB6, 0xD0, 0x68, 0x3E, 0x80, 0x2F, 0x0C, 0xA9, 0xFE, 0x64, 0x53, 0x69, 0x7A,
];

const CONTENT: &[u8] = b"BT /F 12 Tf 20 40 Td (Of the coast) Tj ET";

/// A hexadecimal string.
fn hex(bytes: &[u8]) -> String {
    let digits: String = bytes.iter().map(|byte| format!("{byte:02X}")).collect();
    format!("<{digits}>")
}

/// The file key of Algorithm 2 at revision 2 under no password, for the `/O` that `owner`
/// is and an identifier of the same bytes twice over.
fn file_key(owner: &[u8; 32], permissions: i32, id: &[u8; 16]) -> Vec<u8> {
    let mut input = PAD.to_vec();
    input.extend_from_slice(owner);
    input.extend_from_slice(&permissions.to_le_bytes());
    input.extend_from_slice(id);
    md5(&input)[..5].to_vec()
}

/// A document of one page, all of whose objects but the font are at generations of their
/// own, as those are that were given the number of one that was deleted: sealed under a
/// key for each object (7.6.2) and no password, where `is_sealed`.
fn document(is_sealed: bool) -> Vec<u8> {
    let (owner, id, permissions) = ([0x5A; 32], [7; 16], -4);
    let key = file_key(&owner, permissions, &id);
    let seal = |(num, gen): (u32, u16), data: &[u8]| {
        if !is_sealed {
            return data.to_vec();
        }
        let mut salted = key.clone();
        salted.extend_from_slice(&num.to_le_bytes()[..3]);
        salted.extend_from_slice(&gen.to_le_bytes());
        rc4(&md5(&salted)[..10], data)
    };
    let dict = |text: &str| text.as_bytes().to_vec();
    let mut content = format!("<< /Length {} >>\nstream\n", CONTENT.len()).into_bytes();
    content.extend_from_slice(&seal((4, 1), CONTENT));
    content.extend_from_slice(b"\nendstream");
    let mut objects = vec![
        (1, 3, dict("<< /Type /Catalog /Pages 2 1 R >>")),
        (2, 1, dict("<< /Type /Pages /Kids [3 2 R] /Count 1 >>")),
        (
            3,
            2,
            dict(
                "<< /Type /Page /Parent 2 1 R /MediaBox [0 0 200 100] /Contents 4 1 R \
                 /Resources << /Font << /F 5 0 R >> >> >>",
            ),
        ),
        (4, 1, content),
        (
            5,
            0,
            dict("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>"),
        ),
        (6, 4, dict("<<  /Title 7 1 R  >>")),
        (7, 1, hex(&seal((7, 1), b"Of the coast")).into_bytes()),
    ];
    let mut trailer = format!("/Root 1 3 R /Info 6 4 R /ID [{0} {0}]", hex(&id));
    if is_sealed {
        let encrypt = format!(
            "<< /Filter /Standard /V 1 /R 2 /O {} /U {} /P {permissions} >>",
            hex(&owner),
            hex(&rc4(&key, &PAD)),
        );
        objects.push((8, 0, encrypt.into_bytes()));
        trailer += " /Encrypt 8 0 R";
    }

    let mut out = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut table = format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for (num, gen, object) in &objects {
        table += &format!("{:010} {gen:05} n \n", out.len());
        out.extend_from_slice(format!("{num} {gen} obj\n").as_bytes());
        out.extend_from_slice(object);
        out.extend_from_slice(b"\nendobj\n");
    }
    let (at, size) = (out.len(), objects.len() + 1);
    table += &format!("trailer\n<< /Size {size} {trailer} >>\nstartxref\n{at}\n%%EOF\n");
    out.extend_from_slice(table.as_bytes());
    out
}

/// `bytes`, unlocked where they are sealed.
fn opened(bytes: &[u8]) -> Arc<CosDocument> {
    let doc = CosDocument::open(bytes.to_vec()).expect("it opens");
    if doc.is_encrypted() {
        doc.authenticate("").expect("no password opens it");
    }
    Arc::new(doc)
}

/// The references of `object`, all the way down.
fn references(object: &Object, found: &mut Vec<ObjRef>) {
    match object {
        Object::Ref(r) => found.push(*r),
        Object::Array(items) => items.iter().for_each(|item| references(item, found)),
        Object::Dict(dict) => dict.iter().for_each(|(_, value)| references(value, found)),
        Object::Stream(stream) => {
            let values = stream.dict.iter();
            values.for_each(|(_, value)| references(value, found));
        }
        _ => {}
    }
}

/// Holds every reference in `bytes` to state the generation of the header it leads to, and
/// answers with the generations of the objects of their own.
#[track_caller]
fn held(what: &str, bytes: &[u8]) -> Vec<(u32, u16)> {
    let doc = opened(bytes);
    assert_eq!(doc.ladder_level(), LadderLevel::Trust, "{what}");
    let mut found = Vec::new();
    references(&Object::Dict(doc.trailer().clone()), &mut found);
    let mut generations = Vec::new();
    for (num, entry) in doc.xref().iter() {
        if let XrefEntry::Offset { offset, gen } = entry {
            let at = usize::try_from(offset).expect("it is in the file");
            let header = format!("{num} {gen} obj");
            assert!(bytes[at..].starts_with(header.as_bytes()), "{what}: {num}");
            generations.push((num, gen));
        }
        references(
            &doc.get(ObjRef::new(num, 0)).expect("it is read"),
            &mut found,
        );
    }
    for r in found {
        let gen = match doc.xref().get(r.num) {
            Some(XrefEntry::Offset { gen, .. }) => gen,
            Some(XrefEntry::InStream { .. }) => 0,
            _ => panic!("{what}: {r} is to nothing"),
        };
        assert_eq!(r.gen, gen, "{what}: {r}");
    }
    generations
}

fn text(doc: &CosDocument) -> Vec<u8> {
    let page = pages::at(doc, 0).expect("a page").reference;
    let page = doc.get(page).expect("it is read");
    let contents = page.as_dict().and_then(|page| page.get_ref(Name::CONTENTS));
    let contents = contents.expect("one content stream");
    doc.stream_decoded(contents).expect("it decodes")
}

/// Whatever a rewrite is asked for, its objects are at generation zero and referred to so,
/// where a dictionary that keeps its text has one it can keep.
#[test]
fn a_file_written_whole_has_no_generation_but_the_first() {
    let input = document(false);
    let plain = WriteOptions::default;
    let asked = [
        ("as it is", plain()),
        (
            "packed",
            WriteOptions {
                object_streams: true,
                compress: true,
                ..plain()
            },
        ),
        (
            "for people",
            WriteOptions {
                syntax: ObjectSyntax::Pretty,
                ..plain()
            },
        ),
        (
            "with its metadata as it came",
            WriteOptions {
                verbatim_metadata: true,
                ..plain()
            },
        ),
        (
            "with nothing nobody needs",
            WriteOptions {
                garbage_collect: true,
                deduplicate_streams: true,
                ..plain()
            },
        ),
        (
            "linearized",
            WriteOptions {
                linearize: true,
                ..plain()
            },
        ),
    ];
    for (what, options) in asked {
        let output = DocumentEditor::new(opened(&input)).save(&options);
        rewritten(what, &input, &output);
        let generations = held(what, &output);
        assert!(generations.iter().all(|(_, gen)| *gen == 0), "{what}");
        let doc = opened(&output);
        assert_eq!(text(&doc), CONTENT, "{what}");
        assert_eq!(metadata(&doc).title.as_deref(), Some("Of the coast"));
    }
}

/// An update writes an object again at the generation it had, which what it leaves alone
/// refers to it by, and refers to every other at theirs, whoever made the reference.
#[test]
fn an_update_writes_an_object_again_at_its_generation() {
    let input = document(false);
    let table = b"\nxref\n";
    let place = input.windows(table.len()).position(|bytes| bytes == table);
    let mut lost = input.clone();
    lost[place.expect("a table") + 1] = b'?';
    for (what, input, level) in [
        ("an update", &input, LadderLevel::Trust),
        ("one over a lost table", &lost, LadderLevel::Rescan),
    ] {
        let doc = opened(input);
        assert_eq!(doc.ladder_level(), level, "{what}: the premise");
        let mut editor = DocumentEditor::new(doc);
        assert!(editor.rotate_page(0, 90));
        let _ = editor.set_title("Of the sea");
        let page = ObjRef::new(3, 0);
        let note = editor.allocate();
        let mut dict = Dict::new();
        let rect = [10, 10, 90, 40].map(Object::Int).to_vec();
        for (key, value) in [
            ("Type", Object::Name(editor.intern(b"Annot"))),
            ("Subtype", Object::Name(editor.intern(b"Square"))),
            ("Rect", Object::Array(rect)),
            ("P", Object::Ref(page)),
        ] {
            dict.insert(editor.intern(key.as_bytes()), value);
        }
        editor.put(note, Object::Dict(dict));
        let Some(Object::Dict(mut its_page)) = editor.get(page) else {
            panic!("a page");
        };
        let annots = editor.intern(b"Annots");
        its_page.insert(annots, Object::Array(vec![Object::Ref(note)]));
        editor.put(page, Object::Dict(its_page));

        let options = WriteOptions {
            mode: WriteMode::Incremental,
            ..WriteOptions::default()
        };
        let output = editor.save(&options);
        assert!(output.starts_with(input), "{what}");
        assert_eq!(
            output[input.len()..],
            editor.save_update(&options),
            "{what}"
        );
        rewritten(what, input, &output);
        let generations = held(what, &output);
        let at = |num: u32| generations.iter().find(|row| row.0 == num).map(|row| row.1);
        assert_eq!((at(3), at(6), at(note.num)), (Some(2), Some(4), Some(0)));
        assert_eq!(at(1), Some(3), "what did not change");
    }
}

/// What an update writes of an encrypted document is sealed for the generation it is
/// written at, where each object has a key of its own.
#[test]
fn an_update_seals_an_object_for_its_generation() {
    let input = document(true);
    let doc = opened(&input);
    assert_eq!(text(&doc), CONTENT, "the premise");
    let mut editor = DocumentEditor::new(doc);
    let contents = ObjRef::new(4, 0);
    let mut stream = editor.stored_stream(contents).expect("a stream");
    stream.data = b"0 0 9 9 re f".to_vec();
    editor.put_stream(contents, stream);
    let title = PdfString::literal(b"Of the sea".to_vec());
    editor.put(ObjRef::new(7, 0), Object::String(title));
    let options = WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    };
    let output = editor.save(&options);
    let locked = |bytes: &[u8]| Locked {
        bytes: bytes.to_vec(),
        key: Key::Password(""),
    };
    rewritten("a sealed update", locked(&input), locked(&output));
    held("a sealed update", &output);
    let doc = opened(&output);
    assert_eq!(text(&doc), b"0 0 9 9 re f");
    assert_eq!(metadata(&doc).title.as_deref(), Some("Of the sea"));
}

#[cfg(feature = "signing")]
struct Mark;

#[cfg(feature = "signing")]
impl Signer for Mark {
    fn digest_algorithm(&self) -> DigestAlgorithm {
        DigestAlgorithm::Sha256
    }

    fn sign(&self, _: &[u8]) -> Result<Vec<u8>, SignRefused> {
        Ok(vec![0x30; 64])
    }
}

/// The catalog that a signature is over (Table 254) is named at its generation too.
#[cfg(feature = "signing")]
#[test]
fn a_signature_names_the_catalog_at_its_generation() {
    let input = document(false);
    let mut editor = DocumentEditor::new(opened(&input));
    let name = "Seal".to_string();
    let mut request = SigningRequest::new(SigningTarget::NewInvisibleField { name }, &Mark);
    request.certification = Some(Certification::FormFillAndSigning);
    let options = WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    };
    let output = editor.save_signed(&options, &request).expect("it signs");
    rewritten("a certified document", &input, &output);
    held("a certified document", &output);
    let certified = b"/P 2 /V /1.2 >> /Data 1 3 R";
    let mut windows = output.windows(certified.len());
    assert!(windows.any(|bytes| bytes == certified));
}
