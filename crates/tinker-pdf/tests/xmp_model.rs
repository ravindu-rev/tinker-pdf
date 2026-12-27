//! A document's XMP as data (`tinker_pdf::xmp`): a packet that nothing was changed in is
//! written back as its own bytes, one that is edited says the edit once it is saved and read
//! again, and the PDF/A rules find of a property what they are to find however it is spelled.
//!
//! What each form of RDF is read as, and what an edit leaves as it stood, is held beside the
//! code (`src/xmp/tests.rs`).

mod written_support;

use std::path::{Path, PathBuf};

use proptest::prelude::*;
use tinker_pdf::xmp::{
    XmpArrayKind, XmpDefectKind, XmpEntry, XmpForm, XmpName, XmpPacket, XmpValue,
};
use tinker_pdf::{
    ArchivalLevel, ArchivalPart, ArchivalProfile, DeviceSpace, Document, DocumentBuilder,
    FindingKind, PdfACoverage, SaveOptions, WriteMode, WriteOptions,
};
use written_support::{authored, rewritten};

const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const DC: &str = "http://purl.org/dc/elements/1.1/";
const XMP: &str = "http://ns.adobe.com/xap/1.0/";
const X: &str = "http://example.invalid/x/";

/// A packet that claims `part` of PDF/A, or none where that is 0, and has a node of the
/// `attributes`, with `body` in it.
fn packet(part: u8, attributes: &str, body: &str) -> String {
    let claim = match part {
        0 => String::new(),
        _ => format!(
            "\n<rdf:Description rdf:about=\"\" pdfaid:part=\"{part}\" pdfaid:conformance=\"B\"/>"
        ),
    };
    format!(
        r#"<?xpacket begin="" id="W5M0MpCehiHzreSzNTczkc9d"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="{RDF}"
 xmlns:pdfaid="http://www.aiim.org/pdfa/ns/id/" xmlns:dc="{DC}" xmlns:xmp="{XMP}"
 xmlns:xmpMM="http://ns.adobe.com/xap/1.0/mm/" xmlns:tiff="http://ns.adobe.com/tiff/1.0/"
 xmlns:stRef="http://ns.adobe.com/xap/1.0/sType/ResourceRef#">{claim}
<rdf:Description rdf:about="" {attributes}>
{body}
</rdf:Description></rdf:RDF></x:xmpmeta><?xpacket end="w"?>"#
    )
}

/// A document of one page with `packet` for its metadata.
fn document(packet: &[u8]) -> Vec<u8> {
    let mut builder = DocumentBuilder::new();
    builder.add_page(200.0, 100.0, |page| {
        page.fill_rect(10.0, 10.0, 5.0, 5.0, 0.0)
    });
    let document = Document::open(builder.finish()).expect("the builder's own");
    let mut editor = document.editor();
    let _ = editor.set_xmp_metadata(packet).expect("a catalog");
    editor.save(&WriteOptions::default())
}

/// The packets of `document`: the streams that are metadata.
fn packets(document: &Document) -> Vec<Vec<u8>> {
    let cos = document.cos();
    let (kind, metadata) = (cos.intern(b"Type"), cos.intern(b"Metadata"));
    let numbers = document.editor().object_numbers();
    let mut out = Vec::new();
    for number in numbers {
        let at = tinker_pdf::ObjRef {
            num: number,
            gen: 0,
        };
        let Ok(object) = cos.get(at) else {
            continue;
        };
        let is_metadata = object
            .as_dict()
            .is_some_and(|dict| cos.resolve_key(dict, kind).as_name() == Some(metadata));
        if let Some(packet) = is_metadata.then(|| cos.stream_decoded(at).ok()).flatten() {
            out.push(packet);
        }
    }
    out
}

/// The PDFs that the repository has.
fn committed() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut directories: Vec<PathBuf> = ["tests", "../../testdata", "../../fuzz/corpus"]
        .map(|directory| root.join(directory))
        .to_vec();
    let mut out = Vec::new();
    while let Some(directory) = directories.pop() {
        for entry in std::fs::read_dir(directory).expect("a directory of the repository") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                directories.push(path);
            } else if path.extension().is_some_and(|its| its == "pdf") {
                out.push(path);
            }
        }
    }
    out.sort();
    out
}

/// `text` in each of the encodings that a packet may be in.
fn encodings(text: &str) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    for mark in ["", "\u{FEFF}"] {
        let text = [mark, text].concat();
        let name = |name: &str| format!("{name}, {} bytes of a mark", mark.len());
        let sixteen: Vec<u16> = text.encode_utf16().collect();
        let wide: Vec<u32> = text.chars().map(u32::from).collect();
        out.extend([
            (name("UTF-8"), text.clone().into_bytes()),
            (
                name("UTF-16BE"),
                sixteen.iter().flat_map(|c| c.to_be_bytes()).collect(),
            ),
            (
                name("UTF-16LE"),
                sixteen.iter().flat_map(|c| c.to_le_bytes()).collect(),
            ),
            (
                name("UTF-32BE"),
                wide.iter().flat_map(|c| c.to_be_bytes()).collect(),
            ),
            (
                name("UTF-32LE"),
                wide.iter().flat_map(|c| c.to_le_bytes()).collect(),
            ),
        ]);
    }
    out
}

/// **A packet that nothing was changed in is its own bytes**: those of every committed
/// document, those that this engine writes for each part of PDF/A, those of the PDF/A fixtures
/// in every encoding, and those that are damaged, wherever they break off.
#[test]
fn a_packet_that_is_not_edited_is_written_back_byte_for_byte() {
    let mut count = 0;
    let mut hold = |label: &str, packet: &[u8]| {
        let read = XmpPacket::read(packet);
        assert!(!read.is_edited(), "{label}");
        assert_eq!(read.to_bytes(), packet, "{label}");
        assert_eq!(read.clone().to_bytes(), packet, "{label}");
        count += 1;
    };

    let mut documents = 0;
    for path in committed() {
        let bytes = std::fs::read(&path).expect("it is there");
        // Some that the fuzzers begin with are damaged too far to open.
        let Ok(document) = Document::open(bytes) else {
            continue;
        };
        for password in ["open-sesame", "user"] {
            let _ = document.authenticate(password);
        }
        for packet in packets(&document) {
            hold(&path.display().to_string(), &packet);
        }
        documents += 1;
    }
    assert!(documents > 40, "{documents} committed documents");

    for (part, level) in [
        (ArchivalPart::One, Some(ArchivalLevel::B)),
        (ArchivalPart::Two, Some(ArchivalLevel::U)),
        (ArchivalPart::Three, Some(ArchivalLevel::B)),
        (ArchivalPart::Four, None),
    ] {
        let mut builder = DocumentBuilder::archival(ArchivalProfile {
            part,
            level,
            destination_profile: tinker_pdf::SRGB_PROFILE.to_vec(),
            destination_space: DeviceSpace::Rgb,
            output_condition: "Custom".to_string(),
            language: None,
        });
        if part != ArchivalPart::Four {
            builder.set_info(b"Title", "Tides & <harbours>");
            builder.set_info(b"Author", "Ada");
            builder.set_info(b"CreationDate", "D:20240102030405+01'00'");
        }
        builder.add_page(200.0, 100.0, |page| page.fill_rect(1.0, 1.0, 5.0, 5.0, 0.0));
        let written = builder.finish_archival().expect("it is of the part");
        let document = authored("a packet that the writer makes", &written);
        let own = packets(&document);
        assert_eq!(own.len(), 1);
        hold("the writer's own", &own[0]);
        let read = document.xmp().expect("it has one");
        assert_eq!(read.defects(), [], "{part:?}");
        let its = read.property("http://www.aiim.org/pdfa/ns/id/", "part");
        let number = part.number().to_string();
        assert_eq!(its.and_then(XmpValue::as_text), Some(&*number));
    }

    for (form, _) in FORMS {
        let whole = packet(2, "", &form.replace("NAME", "dc:format"));
        for (encoding, bytes) in encodings(&whole) {
            hold(&format!("{form} in {encoding}"), &bytes);
            let read = XmpPacket::read(&bytes);
            assert_eq!(read.defects(), [], "{form} in {encoding}");
            assert_eq!(read.properties().len(), 3, "{form} in {encoding}");
        }
        for at in (0..whole.len()).step_by(7) {
            hold("one that breaks off", &whole.as_bytes()[..at]);
            let mut damaged = whole.clone().into_bytes();
            damaged[at] ^= 0xA5;
            hold("one with a byte of something else", &damaged);
        }
    }
    println!("RAN: {count} packets are their own bytes");
    assert!(count > 1_000, "{count}");
}

/// **A packet that is edited and read again gives the edit**, through a save of the document
/// that writes all of it anew and one that writes an update, whatever encoding it was in; and
/// what was not changed is there still.
#[test]
fn an_edit_is_there_when_the_document_is_read_again() {
    let body = "<dc:format>application/pdf</dc:format>\n\
                <dc:creator><rdf:Seq><rdf:li>Ada</rdf:li></rdf:Seq></dc:creator>\n\
                <xmp:Label>first</xmp:Label>";
    let mut place = XmpValue::structure(vec![
        XmpEntry::new(XmpName::new(X, "Berth"), XmpValue::text("7 & 8")),
        XmpEntry::new(
            XmpName::new(X, "Page"),
            XmpValue::uri("http://example.invalid/?a=1&b"),
        ),
    ]);
    let by = XmpEntry::new(XmpName::new(X, "By"), XmpValue::text("the harbour master"));
    place.qualifiers.push(by);
    let title = [("x-default", "Tides"), ("de-CH", "Gezeiten é 潮汐")];
    let title = title.map(|(language, text)| (language.to_string(), text.to_string()));

    for (encoding, bytes) in encodings(&packet(0, "dc:source=\"a log\"", body)) {
        let input = document(&bytes);
        let input = authored("a document with a packet", &input);
        let input_bytes = input.cos().bytes().to_vec();
        let mut packet = input.xmp().expect("it has one");
        let names = |namespace: &str, local: &str| XmpName::new(namespace, local);
        packet
            .set(names(DC, "title"), XmpValue::languages(title.to_vec()))
            .expect("a title");
        packet
            .set(names(DC, "creator"), {
                let authors = ["Ada", "Grace"].map(XmpValue::text);
                XmpValue::array(XmpArrayKind::Seq, authors.to_vec())
            })
            .expect("the authors");
        packet
            .set(names(DC, "source"), XmpValue::text("another \"log\""))
            .expect("a source");
        packet
            .set(names(X, "Place"), place.clone())
            .expect("a place");
        assert!(packet.remove(XMP, "Label"));
        assert!(!packet.remove(XMP, "Label"));

        let mut editor = input.editor();
        let _ = editor
            .set_xmp_metadata(&packet.to_bytes())
            .expect("a catalog");
        for mode in [WriteMode::Rewrite, WriteMode::Incremental] {
            let saved = editor.save(&WriteOptions {
                mode,
                ..WriteOptions::default()
            });
            let saved = rewritten("an edited packet, saved", &input_bytes[..], &saved);
            let read = saved.xmp().expect("it has one");
            let label = format!("{encoding}, {mode:?}");
            assert_eq!(read.defects(), [], "{label}");
            assert_eq!(
                read.properties().len(),
                packet.properties().len(),
                "{label}"
            );
            for property in packet.properties() {
                assert!(
                    read.properties().contains(property),
                    "{property:?}: {label}"
                );
            }
            let text = |namespace: &str, local: &str| {
                let value = read.property(namespace, local);
                value.and_then(XmpValue::as_text).map(str::to_string)
            };
            assert_eq!(text(DC, "format").as_deref(), Some("application/pdf"));
            assert_eq!(text(DC, "source").as_deref(), Some("another \"log\""));
            assert_eq!(text(XMP, "Label"), None);
            let title = read
                .property(DC, "title")
                .and_then(|title| title.in_language("de"));
            assert_eq!(title.and_then(XmpValue::as_text), Some("Gezeiten é 潮汐"));
            assert_eq!(read.property(X, "Place"), Some(&place));
        }
    }

    // A document that has none gets one, and one that has none states nothing.
    let mut builder = DocumentBuilder::new();
    builder.add_page(200.0, 100.0, |_| {});
    let bare = Document::open(builder.finish()).expect("the builder's own");
    assert!(bare.xmp().is_none());
    let mut made = XmpPacket::new();
    made.set(
        XmpName::new(DC, "format"),
        XmpValue::text("application/pdf"),
    )
    .expect("a format");
    made.set_about("uuid:1").expect("a URI");
    let mut editor = bare.editor();
    let _ = editor
        .set_xmp_metadata(&made.to_bytes())
        .expect("a catalog");
    let saved = tinker_pdf::write::save(&mut editor, &SaveOptions::default()).bytes;
    let saved = authored("a packet that was made", &saved);
    let read = saved.xmp().expect("it has one");
    assert_eq!((read.defects(), read.about()), (&[][..], "uuid:1"));
    assert_eq!(read.properties(), made.properties());
}

/// What a property is written as, by what ISO 16684-1 has it be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Is {
    Simple,
    Structure,
    Bag,
    Seq,
    Alt,
    Languages,
}

/// Each way to write a property `NAME` whose texts, where it has any, are `VALUE`.
const FORMS: &[(&str, Is)] = &[
    ("<NAME>VALUE</NAME>", Is::Simple),
    ("<NAME xml:lang=\"en\">VALUE</NAME>", Is::Simple),
    ("<NAME><![CDATA[VALUE]]></NAME>", Is::Simple),
    ("<NAME rdf:resource=\"VALUE\"/>", Is::Simple),
    ("<NAME rdf:value=\"VALUE\" stRef:q=\"1\"/>", Is::Simple),
    (
        "<NAME rdf:parseType=\"Resource\"><rdf:value>VALUE</rdf:value><stRef:q>1</stRef:q></NAME>",
        Is::Simple,
    ),
    ("<NAME stRef:filePath=\"VALUE\"/>", Is::Structure),
    (
        "<NAME rdf:parseType=\"Resource\"><stRef:filePath>VALUE</stRef:filePath></NAME>",
        Is::Structure,
    ),
    (
        "<NAME>\n <rdf:Description><stRef:filePath>VALUE</stRef:filePath></rdf:Description>\n</NAME>",
        Is::Structure,
    ),
    ("<NAME><rdf:Description stRef:filePath=\"VALUE\"/></NAME>", Is::Structure),
    ("<NAME><rdf:Bag><rdf:li>VALUE</rdf:li></rdf:Bag></NAME>", Is::Bag),
    ("<NAME>\n <rdf:Seq>\n  <rdf:li>VALUE</rdf:li>\n </rdf:Seq>\n</NAME>", Is::Seq),
    ("<NAME><rdf:Alt><rdf:li>VALUE</rdf:li></rdf:Alt></NAME>", Is::Alt),
    (
        "<NAME><rdf:Alt><rdf:li xml:lang=\"x-default\">VALUE</rdf:li></rdf:Alt></NAME>",
        Is::Languages,
    ),
];

/// **The PDF/A rules find what they are to find of each property, however it is written**: the
/// type that its schema has for it held against each of the forms, one by one, and its text
/// against the type where that has a grammar, under the three parts that ask for it.
#[test]
fn the_rules_of_pdfa_judge_every_form_of_a_property() {
    // A property, what its schema has it be, a value of its type and one that is none.
    let properties = [
        ("dc:format", Is::Simple, "application/pdf", None),
        ("dc:subject", Is::Bag, "harbours", None),
        ("dc:creator", Is::Seq, "Ada", None),
        ("dc:rights", Is::Languages, "nobody's", None),
        ("xmpMM:DerivedFrom", Is::Structure, "a file", None),
        (
            "tiff:ImageWidth",
            Is::Simple,
            "256",
            Some(("an integer", "256 mm")),
        ),
        (
            "tiff:BitsPerSample",
            Is::Seq,
            "8",
            Some(("an integer", "8/1")),
        ),
        (
            "xmp:CreateDate",
            Is::Simple,
            "2024-01-02",
            Some(("a date", "yesterday")),
        ),
        (
            "dc:date",
            Is::Seq,
            "2024-01-02",
            Some(("a date", "2 January")),
        ),
    ];
    let said = |is| match is {
        Is::Simple => "a simple value",
        Is::Structure => "a structure",
        Is::Bag => "an unordered array",
        Is::Seq => "an ordered array",
        Is::Alt => "an alternative array",
        Is::Languages => "a language alternative",
    };
    let findings = |packet: &str| -> Vec<FindingKind> {
        let document = Document::open(document(packet.as_bytes())).expect("it opens");
        let verdict = document.validate_pdfa_with(PdfACoverage::METADATA);
        verdict
            .findings
            .into_iter()
            .map(|finding| finding.kind)
            .collect()
    };
    for part in [1, 2, 3] {
        for (property, is, good, bad) in properties {
            for (form, written) in FORMS {
                let of = |value: &str| {
                    let body = form.replace("NAME", property).replace("VALUE", value);
                    findings(&packet(part, "", &body))
                };
                let label = format!("{property} as {form} under part {part}");
                if *written != is {
                    let wrong = FindingKind::XmpValueTypeMismatch {
                        property: property.to_string(),
                        expected: said(is),
                        found: said(*written),
                    };
                    assert_eq!(of(good), [wrong], "{label}");
                    continue;
                }
                assert_eq!(of(good), [], "{label}");
                if let Some((expected, value)) = bad {
                    let wrong = FindingKind::XmpValueNotOfDeclaredType {
                        property: property.to_string(),
                        expected,
                        found: value.to_string(),
                    };
                    assert_eq!(of(value), [wrong], "{label}");
                }
            }
            // As an attribute of the node, which is a simple value.
            let of = |value: &str| findings(&packet(part, &format!("{property}=\"{value}\""), ""));
            let found = of(good).len();
            assert_eq!(
                found,
                usize::from(is != Is::Simple),
                "{property} under part {part}"
            );
        }
    }
}

fn a_name() -> impl Strategy<Value = XmpName> {
    let namespaces = prop::sample::select(vec![DC, XMP, X, "urn:p:"]);
    let locals = prop::sample::select(vec!["a", "b", "title", "Title-1", "Δ"]);
    let prefixes = prop::sample::select(vec!["", "dc", "x", "xml", "not one"]);
    (namespaces, locals, prefixes).prop_map(|(namespace, local, prefix)| XmpName {
        prefix: prefix.into(),
        ..XmpName::new(namespace, local)
    })
}

/// Entries of names that are each there once.
fn entries_of(entries: Vec<XmpEntry>) -> Vec<XmpEntry> {
    let mut out: Vec<XmpEntry> = Vec::new();
    for entry in entries {
        if out.iter().all(|its| its.name != entry.name) {
            out.push(entry);
        }
    }
    out
}

fn a_value() -> impl Strategy<Value = XmpValue> {
    let text = prop_oneof!["[ -~\u{e9}\u{1d11e}\n\r\t]{0,12}", Just(String::new())];
    let leaf = prop_oneof![
        text.clone().prop_map(|text| XmpValue::text(&text)),
        text.prop_map(|text| XmpValue::uri(&text)),
    ];
    leaf.prop_recursive(4, 24, 4, |inner| {
        let entry = (a_name(), inner.clone()).prop_map(|(name, value)| XmpEntry { name, value });
        let entries = prop::collection::vec(entry, 0..4)
            .prop_map(entries_of)
            .boxed();
        let kind = prop_oneof![
            Just(XmpArrayKind::Bag),
            Just(XmpArrayKind::Seq),
            Just(XmpArrayKind::Alt)
        ];
        let items = prop::collection::vec(inner.clone(), 0..4);
        let form = prop_oneof![
            entries.clone().prop_map(XmpForm::Structure),
            (kind, items).prop_map(|(kind, items)| XmpForm::Array { kind, items }),
            inner.prop_map(|value| value.form),
        ];
        let language = prop::option::of(prop::sample::select(vec!["en", "x-default", "de-CH"]));
        (form, language, entries).prop_map(|(form, language, qualifiers)| XmpValue {
            form,
            language: language.map(str::to_string),
            qualifiers,
        })
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Arbitrary bytes are read as something, never panic, and are written back; and so is a
    /// packet with anything put into it anywhere, which takes an edit as well.
    #[test]
    fn arbitrary_packets_never_panic(
        bytes in prop::collection::vec(any::<u8>(), 0..200),
        at in any::<prop::sample::Index>(),
        value in a_value(),
    ) {
        prop_assert_eq!(XmpPacket::read(&bytes).to_bytes(), bytes.clone());
        let mut whole = packet(2, "dc:source=\"a\"", FORMS[6].0).into_bytes();
        let at = at.index(whole.len());
        whole.splice(at..at, bytes);
        let mut read = XmpPacket::read(&whole);
        prop_assert_eq!(&read.to_bytes(), &whole);
        read.remove(DC, "source");
        read.set(XmpName::new(X, "new"), value.clone()).expect("a property");
        let again = XmpPacket::read(&read.to_bytes());
        prop_assert_eq!(again.property(X, "new"), Some(&value));
    }

    /// Any value under any name is written and read back as it is, into a packet of any
    /// layout, and leaves nothing to be told of; and it is taken out again.
    #[test]
    fn any_property_reads_back_as_it_was_set(
        properties in prop::collection::vec((a_name(), a_value()), 1..5),
        spaces in 0usize..400,
        form in 0..FORMS.len(),
        encoding in 0usize..10,
    ) {
        let body = FORMS[form].0.replace("NAME", "dc:format");
        let whole = packet(2, "dc:source=\"a\"", &body);
        let whole = whole.replace("</x:xmpmeta>", &format!("</x:xmpmeta>{}", " ".repeat(spaces)));
        let there = encodings(&whole).swap_remove(encoding).1;
        for (base, count) in [(XmpPacket::read(&there), 4), (XmpPacket::new(), 0)] {
            let mut packet = base.clone();
            prop_assert_eq!(packet.properties().len(), count);
            for (name, value) in &properties {
                packet.set(name.clone(), value.clone()).expect("a property");
            }
            let written = packet.to_bytes();
            let again = XmpPacket::read(&written);
            prop_assert_eq!(again.defects(), &[]);
            prop_assert_eq!(again.properties().len(), packet.properties().len());
            for property in packet.properties() {
                let its = again.property(&property.name.namespace, &property.name.local);
                prop_assert_eq!(its, Some(&property.value));
            }
            for (name, _) in &properties {
                packet.remove(&name.namespace, &name.local);
            }
            let without = XmpPacket::read(&packet.to_bytes());
            prop_assert_eq!(without.properties(), packet.properties());
            let kinds: Vec<XmpDefectKind> = without.defects().iter().map(|its| its.kind).collect();
            prop_assert_eq!(kinds, vec![]);
        }
    }
}
