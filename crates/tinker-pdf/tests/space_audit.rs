//! Where the bytes of a file go ([`tinker_pdf::space_audit`]): the uses add up to the length of
//! every committed document, whole and damaged, and each object of a document made here is of the
//! use it is there for, by the bytes it was written in.

use std::collections::BTreeMap;
use std::fmt::Write;

use tinker_pdf::space_audit::{audit, SpaceAudit, SpaceUse};
use tinker_pdf::{Document, Encryption, ObjRef, WriteMode, WriteOptions};

mod written_support;
use written_support::{rewritten, Handed, Key, Locked};

mod committed_support;
use committed_support::{committed, Source};

/// The audit of `bytes`, whose uses add up to their length and whose objects are listed from the
/// largest on.
fn audited(label: &str, bytes: &[u8]) -> Option<SpaceAudit> {
    let document = Document::open(bytes.to_vec()).ok()?;
    let audit = held(label, &document);
    // A document that is no PDF is audited as the one that is made of it.
    if bytes.starts_with(b"%PDF") {
        assert_eq!(audit.length, bytes.len() as u64, "{label}");
    }
    Some(audit)
}

fn held(label: &str, document: &Document) -> SpaceAudit {
    let audit = audit(document, usize::MAX);
    let length = document.cos().bytes().len() as u64;
    assert_eq!(audit.length, length, "{label}");
    let uses: u64 = audit.uses.iter().map(|taken| taken.bytes).sum();
    assert_eq!(uses, length, "{label}: {:?}", audit.uses);
    let is_down = |one: u64, other: u64| one >= other;
    assert!(
        audit.uses.is_sorted_by(|a, b| is_down(a.bytes, b.bytes)),
        "{label}"
    );
    assert!(
        audit.largest.is_sorted_by(|a, b| is_down(a.bytes, b.bytes)),
        "{label}"
    );
    // What the objects take is what their uses do, but for what is no object.
    let mut of: BTreeMap<SpaceUse, (u64, u32)> = BTreeMap::new();
    for space in &audit.largest {
        let of = of.entry(space.of).or_default();
        *of = (of.0 + space.bytes, of.1 + 1);
    }
    for taken in &audit.uses {
        let (bytes, objects) = of.get(&taken.of).copied().unwrap_or_default();
        assert_eq!(objects, taken.objects, "{label}: {taken:?}");
        let has_more = matches!(
            taken.of,
            SpaceUse::CrossReference | SpaceUse::Spacing | SpaceUse::Unknown
        );
        assert!(
            bytes == taken.bytes || (has_more && bytes < taken.bytes),
            "{label}: {taken:?}"
        );
    }
    let few = audit_of(document, 3);
    assert_eq!(few.uses, audit.uses, "{label}");
    assert_eq!(
        few.largest,
        audit.largest[..audit.largest.len().min(3)],
        "{label}"
    );
    audit
}

fn audit_of(document: &Document, largest: usize) -> SpaceAudit {
    audit(document, largest)
}

/// **The uses of each committed document add up to its length**, of what each way of writing it
/// makes of it, and of what is left of it when it is cut short, when bytes stand before it, and
/// when some of it is written over.
#[test]
fn the_uses_of_each_committed_document_add_up_to_its_length() {
    let (mut damaged_ones, mut open) = (0, 0);
    for name in committed() {
        let source = Source::open(&name);
        held(&name, &source.doc);
        let bytes = source.doc.cos().bytes();
        for (how, options) in [
            (
                "packed",
                WriteOptions {
                    object_streams: true,
                    compress: true,
                    ..WriteOptions::default()
                },
            ),
            (
                "linearized",
                WriteOptions {
                    linearize: true,
                    ..WriteOptions::default()
                },
            ),
            (
                "updated",
                WriteOptions {
                    mode: WriteMode::Incremental,
                    ..WriteOptions::default()
                },
            ),
        ] {
            let mut editor = source.doc.editor();
            if how == "updated" {
                assert!(editor.rotate_page(0, 90), "{name}");
            }
            let label = format!("{name}, {how}");
            let saved = editor.save(&options);
            // An update is sealed as the file is that it is of.
            let password = source.password.filter(|_| how == "updated");
            let handed: Handed<'_> = match password.map(Key::Password) {
                Some(key) => {
                    let bytes = saved.clone();
                    Locked { bytes, key }.into()
                }
                None => saved.clone().into(),
            };
            source.written(&label, handed);
            audited(&label, &saved);
        }
        let third = bytes.len() / 3;
        let mut over = bytes.to_vec();
        for at in (third..bytes.len()).step_by(bytes.len() / 7 + 1) {
            let end = (at + 9).min(over.len());
            over[at..end].fill(b'7');
        }
        for (how, damaged) in [
            ("cut", bytes[..2 * third].to_vec()),
            ("behind others", [b"some bytes\n", bytes].concat()),
            ("written over", over),
        ] {
            damaged_ones += 1;
            open += usize::from(audited(&format!("{name}, {how}"), &damaged).is_some());
        }
    }
    // Some are no document any more, and of the others there is something to add up.
    assert!(open * 2 > damaged_ones, "{open} of {damaged_ones}");
}

/// A file of these objects, each with its number, in the order they stand, with a table of
/// them and `more` in its trailer; and how many bytes each of them is in it.
fn file(objects: &[(u32, &str)], more: &str) -> (Vec<u8>, BTreeMap<u32, u64>) {
    let mut out = String::from("%PDF-1.7\n");
    let lengths = write_objects(&mut out, objects, more, None);
    (out.into_bytes(), lengths)
}

/// Writes the objects on `out`, and their table, which is behind the one at `previous`.
fn write_objects(
    out: &mut String,
    objects: &[(u32, &str)],
    more: &str,
    previous: Option<usize>,
) -> BTreeMap<u32, u64> {
    let mut lengths = BTreeMap::new();
    let mut entries = String::new();
    for (num, object) in objects {
        let at = out.len();
        write!(out, "{num} 0 obj\n{object}\nendobj").expect("a string takes it");
        lengths.insert(*num, (out.len() - at) as u64);
        out.push('\n');
        write!(entries, "{num} 1\n{at:010} 00000 n \n").expect("it does");
    }
    let table = out.len();
    let previous = previous.map_or(String::new(), |at| format!("/Prev {at} "));
    writeln!(
        out,
        "xref\n0 1\n0000000000 65535 f \n{entries}trailer\n\
         << /Size 90 /Root 1 0 R {previous}{more}>>\nstartxref\n{table}\n%%EOF"
    )
    .expect("it does");
    lengths
}

/// What each object of `audit` is for, by its number, and its bytes.
fn objects(audit: &SpaceAudit) -> BTreeMap<u32, Vec<(SpaceUse, u64)>> {
    let mut out: BTreeMap<u32, Vec<(SpaceUse, u64)>> = BTreeMap::new();
    for space in &audit.largest {
        out.entry(space.object.num)
            .or_default()
            .push((space.of, space.bytes));
    }
    out
}

/// **Each object is of the use it is there for**: what it says it is, and where it does not say,
/// what leads to it; whole, from its number to its `endobj`.
#[test]
fn each_object_is_of_the_use_it_is_there_for() {
    let stream = |dict: &str, data: &str| {
        format!(
            "<< {dict} /Length {} >>\nstream\n{data}\nendstream",
            data.len()
        )
    };
    let image = "/Type /XObject /Subtype /Image /Width 1 /Height 1 /BitsPerComponent 8";
    let form = "/Type /XObject /Subtype /Form /BBox [0 0 9 9]";
    let of: Vec<(u32, SpaceUse, String)> = vec![
        (
            1,
            SpaceUse::Document,
            "<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 40 0 R /AcroForm 50 0 R \
             /Metadata 70 0 R /Names << /EmbeddedFiles 60 0 R >> /Outlines 80 0 R \
             /OutputIntents [<< /DestOutputProfile 33 0 R >>] >>"
                .to_string(),
        ),
        (2, SpaceUse::Document, "<< /Type /Pages /Kids 3 0 R /Count 1 >>".to_string()),
        (3, SpaceUse::Document, "[4 0 R]".to_string()),
        (
            4,
            SpaceUse::Document,
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 99 99] /Contents [10 0 R] \
             /Resources 11 0 R /Annots 55 0 R /Thumb 75 0 R /Metadata 71 0 R >>"
                .to_string(),
        ),
        (10, SpaceUse::Content, format!("<< /Length 12 0 R >>\nstream\n{}\nendstream", "q Q")),
        (12, SpaceUse::Content, "3".to_string()),
        (
            11,
            SpaceUse::Content,
            "<< /Font << /F1 20 0 R >> /XObject << /Im 13 0 R /Fm 14 0 R >> \
             /ExtGState << /G 30 0 R >> /ColorSpace 31 0 R /Pattern << /P 15 0 R >> >>"
                .to_string(),
        ),
        (13, SpaceUse::Images, stream(&format!("{image} /ColorSpace 32 0 R /SMask 16 0 R"), "a")),
        (
            16,
            SpaceUse::Images,
            stream(
                "/Type /XObject /Subtype 17 0 R /Width 1 /Height 1 /BitsPerComponent 8 \
                 /ColorSpace /DeviceGray",
                "b",
            ),
        ),
        (17, SpaceUse::Images, "/Image".to_string()),
        (14, SpaceUse::Content, stream(form, "q Q q Q")),
        (15, SpaceUse::Content, stream("/PatternType 1 /BBox [0 0 1 1] /XStep 1 /YStep 1", "f")),
        (
            20,
            SpaceUse::Fonts,
            "<< /Type /Font /Subtype /TrueType /BaseFont /A /FontDescriptor 21 0 R \
             /Widths 22 0 R >>"
                .to_string(),
        ),
        (21, SpaceUse::Fonts, "<< /Type /FontDescriptor /FontFile2 23 0 R >>".to_string()),
        (22, SpaceUse::Fonts, "[1 2 3]".to_string()),
        (23, SpaceUse::Fonts, stream("/Length1 24 0 R", "program")),
        (24, SpaceUse::Fonts, "7".to_string()),
        (30, SpaceUse::Graphics, "<< /Type /ExtGState /CA 1 >>".to_string()),
        (31, SpaceUse::Graphics, "<< /CS [/ICCBased 33 0 R] >>".to_string()),
        (32, SpaceUse::Graphics, "[/Separation /Ink /DeviceGray 34 0 R]".to_string()),
        (33, SpaceUse::Graphics, stream("/N 3", "profile")),
        (
            34,
            SpaceUse::Graphics,
            "<< /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [1] /N 1 >>".to_string(),
        ),
        (
            40,
            SpaceUse::Structure,
            "<< /Type /StructTreeRoot /K 41 0 R /ParentTree 42 0 R >>".to_string(),
        ),
        (41, SpaceUse::Structure, "<< /S /P /P 40 0 R /Pg 4 0 R /K [0] >>".to_string()),
        (42, SpaceUse::Structure, "<< /Nums [0 41 0 R] >>".to_string()),
        (50, SpaceUse::Forms, "<< /Fields [51 0 R] /DR << /Font << /H 25 0 R >> >> >>".to_string()),
        (25, SpaceUse::Fonts, "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string()),
        (51, SpaceUse::Forms, "<< /FT /Tx /T (a) /Kids [52 0 R] >>".to_string()),
        (
            52,
            SpaceUse::Forms,
            "<< /Type /Annot /Subtype /Widget /Parent 51 0 R /Rect [0 0 9 9] /AP << /N 53 0 R >> >>"
                .to_string(),
        ),
        (53, SpaceUse::Forms, stream(form, "q Q")),
        (55, SpaceUse::Annotations, "[52 0 R 56 0 R]".to_string()),
        (
            56,
            SpaceUse::Annotations,
            "<< /Type /Annot /Subtype /Square /Rect [0 0 9 9] /AP 57 0 R /P 4 0 R >>".to_string(),
        ),
        (57, SpaceUse::Annotations, "<< /N 58 0 R >>".to_string()),
        (58, SpaceUse::Annotations, stream(form, "0 0 9 9 re S")),
        (60, SpaceUse::Attachments, "<< /Names [(a) 61 0 R] >>".to_string()),
        (61, SpaceUse::Attachments, "<< /Type /Filespec /F (a) /EF << /F 62 0 R >> >>".to_string()),
        (62, SpaceUse::Attachments, stream("/Type /EmbeddedFile", "a file")),
        (70, SpaceUse::Metadata, stream("/Type /Metadata /Subtype /XML", "<x/>")),
        (71, SpaceUse::Metadata, stream("/Type /Metadata /Subtype /XML", "<y/>")),
        (72, SpaceUse::Metadata, "<< /Title 73 0 R >>".to_string()),
        (73, SpaceUse::Metadata, "(a title)".to_string()),
        (75, SpaceUse::Thumbnails, stream(&format!("{image} /ColorSpace 76 0 R"), "t")),
        (76, SpaceUse::Thumbnails, "[/Indexed /DeviceGray 0 <00>]".to_string()),
        (
            80,
            SpaceUse::Document,
            "<< /Type /Outlines /First 81 0 R /Last 81 0 R /Count 1 >>".to_string(),
        ),
        (
            81,
            SpaceUse::Document,
            "<< /Title (one) /Parent 80 0 R /Dest [4 0 R /Fit] >>".to_string(),
        ),
        (85, SpaceUse::Unreferenced, stream(&format!("{image} /ColorSpace /DeviceGray"), "u")),
    ];
    let texts: Vec<(u32, &str)> = of
        .iter()
        .map(|(num, _, text)| (*num, text.as_str()))
        .collect();
    let (bytes, lengths) = file(&texts, "/Info 72 0 R ");
    let audit = audited("a document of everything", &bytes).expect("it opens");
    let objects = objects(&audit);
    assert_eq!(objects.len(), of.len());
    for (num, wanted, _) in &of {
        assert_eq!(objects[num], [(*wanted, lengths[num])], "object {num}");
    }
    // The header, and the ends of lines.
    let spacing = audit.bytes(SpaceUse::Spacing);
    assert!(
        (9..=9 + 3 * of.len() as u64).contains(&spacing),
        "{spacing}"
    );
    assert_eq!(audit.bytes(SpaceUse::Unknown), 0);
    // Twenty bytes for each entry, and the number before it.
    assert!(audit.bytes(SpaceUse::CrossReference) > 24 * of.len() as u64);
}

/// **What a later revision replaced or freed is an old revision's**, a number of an object stream
/// that it has elsewhere among them, and what nothing accounts for is by itself.
#[test]
fn what_a_later_revision_replaced_is_an_old_ones() {
    let (first, was) = file(
        &[
            (1, "<< /Type /Catalog /Pages 2 0 R >>"),
            (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
            (
                3,
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] /Contents 4 0 R >>",
            ),
            (4, "<< /Length 3 >>\nstream\nq Q\nendstream"),
            (5, "(is not used)"),
        ],
        "",
    );
    let previous = first.len() - "%%EOF\n".len();
    let text = String::from_utf8(first).expect("ASCII");
    let previous: usize = text[..previous]
        .lines()
        .last()
        .and_then(|line| line.parse().ok())
        .expect("where the table is");
    let mut whole = text.clone();
    let is = write_objects(
        &mut whole,
        &[(4, "<< /Length 7 >>\nstream\nq Q q Q\nendstream")],
        "",
        Some(previous),
    );
    whole.push_str("junk that no one wrote for a reader");
    let audit = audited("two revisions", whole.as_bytes()).expect("it opens");
    let objects = objects(&audit);
    assert_eq!(objects[&5], [(SpaceUse::Unreferenced, was[&5])]);
    let mut fourth = objects[&4].clone();
    fourth.sort_unstable();
    let old = (SpaceUse::OldRevisions, was[&4]);
    assert_eq!(fourth, [(SpaceUse::Content, is[&4]), old]);
    let junk = "junk that no one wrote for a reader";
    let words = junk.split(' ').map(str::len).sum::<usize>() as u64;
    assert_eq!(audit.bytes(SpaceUse::Unknown), words);
}

/// **An object is where its entry leads**, which may be to the white space and the comments
/// before it (7.2.3), or into a word that something else begins; and one of the same number that
/// stands elsewhere is not it.
#[test]
fn an_object_is_where_its_entry_leads() {
    let mut out = String::from("%PDF-1.7\n");
    let mut entries = Vec::new();
    for (num, before, object) in [
        (1, "", "<< /Type /Catalog /Pages 2 0 R /Metadata 7 0 R >>"),
        (2, " \n\t ", "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
        (
            3,
            "% one\n %\r\n% another\n",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] /Contents 4 0 R >>",
        ),
        (4, "", "<< /Length 5 0 R >>\nstream\nq Q\nendstream"),
        (5, "", "3"),
    ] {
        // The entry of the fifth leads into a word, and what stands before it is its own.
        out.push_str(if num == 5 {
            "a-word"
        } else {
            "6 0 obj (6) endobj\n"
        });
        entries.push(out.len());
        write!(out, "{before}{num} 0 obj\n{object}\nendobj\n").expect("a string takes it");
    }
    // One of the third's number, which no entry leads to.
    out.push_str("3 0 obj\n(third)\nendobj\n");
    let table = out.len();
    let entries: String = entries
        .iter()
        .map(|at| format!("{at:010} 00000 n \n"))
        .collect();
    write!(
        out,
        "xref\n0 6\n0000000000 65535 f \n{entries}trailer\n<< /Size 6 /Root 1 0 R >>\n\
         startxref\n{table}\n%%EOF\n"
    )
    .expect("it does");

    let audit = audited("where they are", out.as_bytes()).expect("it opens");
    let objects = objects(&audit);
    let uses = |num: u32| -> Vec<SpaceUse> { objects[&num].iter().map(|(of, _)| *of).collect() };
    assert_eq!(
        (uses(1), uses(2)),
        (vec![SpaceUse::Document], vec![SpaceUse::Document])
    );
    assert_eq!(
        (uses(4), uses(5)),
        (vec![SpaceUse::Content], vec![SpaceUse::Content])
    );
    assert_eq!(uses(3), [SpaceUse::Document, SpaceUse::OldRevisions]);
    assert_eq!(uses(6), [SpaceUse::Unreferenced; 4]);
    assert_eq!(audit.bytes(SpaceUse::Unknown), "a-word".len() as u64);
}

/// **What is gone over for one entry is not gone over for each**: a hundred thousand entries
/// lead into one white space of a million bytes, each to a byte of its own, and one of them is
/// right, for one object stands behind it. The file opens and is audited in as many steps as it
/// has bytes, some times over, where looking behind each entry by itself is fifty thousand
/// million.
#[test]
fn a_white_space_that_every_entry_leads_into_is_gone_over_once() {
    let mut out = String::from("%PDF-1.7\n");
    let catalog = out.len();
    out.push_str("1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
    let pages = out.len();
    out.push_str("2 0 obj\n<< /Type /Pages /Kids [] /Count 0 >>\nendobj\n");
    let space = out.len();
    out.push_str(&" ".repeat(1_000_000));
    out.push_str("3 0 obj\n(it)\nendobj\n");
    let table = out.len();
    let entry = |at: usize| format!("{at:010} 00000 n \n");
    let many = 100_000;
    write!(
        out,
        "xref\n0 {}\n0000000000 65535 f \n{}{}{}trailer\n<< /Size {} /Root 1 0 R >>\n\
         startxref\n{table}\n%%EOF\n",
        many + 3,
        entry(catalog),
        entry(pages),
        (0..many).map(|at| entry(space + at)).collect::<String>(),
        many + 3,
    )
    .expect("a string takes it");
    let audit = audited("one white space", out.as_bytes()).expect("it opens");
    let third = "3 0 obj\n(it)\nendobj".len() as u64;
    let objects = objects(&audit);
    assert_eq!(
        objects[&3].iter().map(|(_, bytes)| bytes).sum::<u64>(),
        third
    );
    assert!(audit.bytes(SpaceUse::Spacing) > 1_000_000);
}

/// What an object stream takes is given to the objects in it, and one that a password seals is
/// known no better than that.
#[test]
fn what_is_packed_is_of_what_is_in_it() {
    let source = Source::open("testdata/annotations.pdf");
    let packed = WriteOptions {
        object_streams: true,
        compress: true,
        ..WriteOptions::default()
    };
    let bytes = source.doc.editor().save(&packed);
    rewritten("packed", source.doc.cos().bytes(), &bytes[..]);
    let document = Document::open(bytes).expect("it opens");
    let audit = held("packed", &document);
    // Every object that the document has but its containers is of a use, and none is unknown.
    let containers = document.cos().xref().iter().filter(|(num, _)| {
        let object = document.cos().get(ObjRef::new(*num, 0));
        let kind = object.ok().and_then(|object| {
            let kind = object.as_dict()?.get_name(tinker_pdf::Name::TYPE)?;
            document.cos().name_bytes(kind)
        });
        kind.as_deref() == Some(b"ObjStm")
    });
    let containers = containers.count();
    assert!(containers > 0);
    let in_use = document
        .cos()
        .xref()
        .iter()
        .filter(|(num, _)| *num != 0)
        .count();
    assert_eq!(audit.largest.len(), in_use - containers);
    assert_eq!(audit.bytes(SpaceUse::Unknown), 0);
    let annotations = audit
        .uses
        .iter()
        .find(|taken| taken.of == SpaceUse::Annotations);
    assert!(
        annotations.is_some_and(|taken| taken.objects > 5),
        "{:?}",
        audit.uses
    );

    let sealed = WriteOptions {
        encryption: Some(Encryption {
            user_password: "user".to_string(),
            owner_password: "owner".to_string(),
            permissions: -4,
            entropy: [3; 48],
        }),
        ..packed
    };
    let bytes = source.doc.editor().save(&sealed);
    let locked = Locked {
        bytes: bytes.clone(),
        key: Key::Password("user"),
    };
    rewritten("sealed", source.doc.cos().bytes(), locked);
    let locked = audited("sealed", &bytes).expect("it opens");
    assert!(locked.bytes(SpaceUse::Unknown) > 0, "{:?}", locked.uses);
    let open = Document::open(bytes).expect("it opens");
    open.authenticate("user").expect("its password");
    let open = held("unsealed", &open);
    assert_eq!(open.bytes(SpaceUse::Unknown), 0);
}
