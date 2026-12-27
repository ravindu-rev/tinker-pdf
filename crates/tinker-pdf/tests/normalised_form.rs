//! The normalised form of a file ([`WriteOptions::normalised`]), the one that is read,
//! compared and edited as text: every stream decompressed, each object on a line, and what
//! it was in the file it came from beside it. Every document the tree commits is written so,
//! and the shapes that none of them has; and each is read again and held to the objects that
//! it had, a value of every one told from any other.

use std::collections::BTreeMap;
use std::fmt::Write;

use tinker_pdf::write::{save, FontPolicy, SaveOptions};
use tinker_pdf::{
    Document, Encryption, ObjRef, Object, ObjectSyntax, WriteMode, WriteOptions, XrefEntry,
};
use tinker_pdf_cos::Dict;

mod written_support;
use written_support::rewritten;

mod committed_support;
use committed_support::{committed, shown_at, streams, Source};

#[path = "../../tinker-pdf-cos/tests/packed_support/mod.rs"]
mod packed_support;

mod odd_support;

/// The keys that say how the data of a stream is stored, which a file whose filters are
/// undone says otherwise (7.3.8.2, Table 5).
const STORED: [&[u8]; 4] = [b"Length", b"Filter", b"DecodeParms", b"DP"];

/// What a trailer says of the file it is of: how long its table is, where the one before is
/// and how it was sealed, and in a cross-reference stream how that is laid out (7.5.5, 7.5.8).
const OF_THE_FILE: [&[u8]; 7] = [
    b"Size", b"Prev", b"XRefStm", b"Encrypt", b"Type", b"W", b"Index",
];

/// Where what refers to an object is to be taken to: another number for it.
type Moved<'m> = &'m dyn Fn(u32) -> u32;

/// `object` with all that it is said, so that no other says the same: whether a number is
/// whole or a real and which, to the last bit, the bytes of a name and of a string, and how
/// the string was spelled. A reference is to a number, for a rewrite has every object at
/// generation zero.
fn told(doc: &Document, object: &Object, moved: Moved<'_>) -> String {
    fn tell(doc: &Document, object: &Object, moved: Moved<'_>, out: &mut String) {
        let written = match object {
            Object::Null => write!(out, "null "),
            Object::Bool(value) => write!(out, "{value} "),
            Object::Int(value) => write!(out, "whole {value} "),
            Object::Real(value) => write!(out, "real {:016X} ", value.to_bits()),
            Object::String(string) => write!(out, "{:?} in digits: {} ", string.bytes, string.hex),
            Object::Name(name) => write!(out, "/{:?} ", doc.cos().name_bytes(*name)),
            Object::Ref(r) => write!(out, "to {} ", moved(r.num)),
            Object::Array(items) => {
                out.push_str("[ ");
                items.iter().for_each(|item| tell(doc, item, moved, out));
                write!(out, "] ")
            }
            Object::Dict(dict) => {
                out.push_str(&told_but(doc, dict, &[], moved));
                Ok(())
            }
            Object::Stream(_) => panic!("a stream in an object"),
        };
        written.expect("a string takes it");
    }
    let mut out = String::new();
    tell(doc, object, moved, &mut out);
    out
}

/// [`told`] of the entries of `dict` but for those of the keys `but`.
fn told_but(doc: &Document, dict: &Dict, but: &[&[u8]], moved: Moved<'_>) -> String {
    let mut out = String::from("<< ");
    for (key, value) in dict.iter() {
        let key = doc.cos().name_bytes(*key).expect("a name of the document");
        if !but.contains(&key.as_ref()) {
            write!(out, "/{key:?} {}", told(doc, value, moved)).expect("a string takes it");
        }
    }
    out + ">> "
}

/// An object of a document, all that it is ([`told`]).
#[derive(Debug, PartialEq)]
struct Numbered {
    /// Its value, or of a stream what its dictionary says but for how its data is stored.
    value: String,
    /// The data of a stream, without the filters that are undone.
    data: Option<Vec<u8>>,
}

/// The objects of `doc` that a rewrite is of, each by the number that `moved` has for it:
/// all but what the file says of its own layout, which is its cross-reference streams, its
/// object streams, the parameters of a linearized one and what it is encrypted with.
fn objects(doc: &Document, moved: Moved<'_>) -> BTreeMap<u32, Numbered> {
    let cos = doc.cos();
    let sealed = cos.trailer().get_ref(cos.intern(b"Encrypt"));
    let of_the_file = |dict: &Dict| {
        let kind = cos.resolve_key(dict, cos.intern(b"Type"));
        let kind = kind.as_name().and_then(|name| cos.name_bytes(name));
        matches!(kind.as_deref(), Some(b"XRef" | b"ObjStm"))
            || dict.contains_key(cos.intern(b"Linearized"))
    };
    let mut found = BTreeMap::new();
    for (num, _) in cos.xref().iter() {
        let at = ObjRef::new(num, 0);
        let Ok(object) = cos.get(at) else { continue };
        let is_sealing = sealed.is_some_and(|sealed| sealed.num == num);
        let numbered = match object.as_ref() {
            _ if is_sealing => continue,
            Object::Null => continue,
            Object::Dict(dict) if of_the_file(dict) => continue,
            Object::Stream(stream) if of_the_file(&stream.dict) => continue,
            Object::Stream(stream) => Numbered {
                value: told_but(doc, &stream.dict, &STORED, moved),
                data: Some(cos.stream_decoded(at).expect("a stream's data")),
            },
            other => Numbered {
                value: told(doc, other, moved),
                data: None,
            },
        };
        found.insert(moved(num), numbered);
    }
    found
}

/// Holds the trailer of `written` to say of the document what that of `source` does, each
/// object by the number that `moved` has for it. A file that had no identifier has one now.
#[track_caller]
fn same_trailer(label: &str, source: &Document, written: &Document, moved: Moved<'_>) {
    let mut but: Vec<&[u8]> = OF_THE_FILE.into_iter().chain(STORED).collect();
    let cos = source.cos();
    if !cos.trailer().contains_key(cos.intern(b"ID")) {
        but.push(b"ID");
    }
    let said = told_but(source, cos.trailer(), &but, IN_PLACE);
    let says = told_but(written, written.cos().trailer(), &but, moved);
    assert_eq!(says, said, "{label}: the trailer");
}

/// Every object where it is.
const IN_PLACE: Moved<'static> = &|num| num;

/// What each object of the file `bytes`, which `written` is open from, says it was, where it
/// does. Holds each to be on one line from its number to the end of it, but for the data of a
/// stream, which stands between two; and where nothing else is among them, as in every file
/// but a linearized one, that each begins where the one before it ends, and that the first is
/// after the two lines of the header and the last before the cross-reference table.
#[track_caller]
fn lines(
    label: &str,
    bytes: &[u8],
    written: &Document,
    (from, are_alone): (usize, bool),
) -> BTreeMap<u32, ObjRef> {
    let cos = written.cos();
    let line = |at: usize| {
        let len = bytes[at..].iter().position(|byte| *byte == b'\n');
        let line = &bytes[at..at + len.expect("its end")];
        assert!(
            line.iter().all(|byte| matches!(byte, b' '..=b'~')),
            "{label}: at {at}"
        );
        std::str::from_utf8(line).expect("ASCII")
    };
    let mut rows = Vec::new();
    for (num, entry) in cos.xref().iter() {
        match entry {
            XrefEntry::Offset { offset, gen } => rows.push((offset as usize, num, gen)),
            XrefEntry::InStream { .. } => panic!("{label}: {num} is on no line"),
            XrefEntry::Free { .. } => {}
        }
    }
    rows.sort_unstable();
    rows.retain(|(at, ..)| *at >= from);
    let mut next = rows.first().expect("an object").0;
    if are_alone && from == 0 {
        let header = &bytes[..next];
        assert_eq!(
            header.iter().filter(|byte| **byte == b'\n').count(),
            2,
            "{label}"
        );
    }
    let mut were = BTreeMap::new();
    for (at, num, gen) in rows {
        assert!(
            at == next || !are_alone,
            "{label}: {num} is not after the one before it"
        );
        let object = cos.get(ObjRef::new(num, gen)).expect("an object");
        let first = line(at);
        let begun = first.strip_prefix(&format!("{num} {gen} obj "));
        let begun = begun.unwrap_or_else(|| panic!("{label}: {first}"));
        let (last, end) = match object.as_stream() {
            None => (begun, at + first.len() + 1),
            Some(stream) => {
                assert!(begun.ends_with(" stream"), "{label}: {first}");
                let data = stream.data_range();
                assert_eq!(data.start as usize, at + first.len() + 1, "{label}: {num}");
                let after = data.end as usize;
                assert_eq!(bytes[after], b'\n', "{label}: {num}");
                let last = line(after + 1);
                assert!(last.starts_with("endstream endobj"), "{label}: {last}");
                (last, after + 1 + last.len() + 1)
            }
        };
        next = end;
        if !last.ends_with(" endobj") {
            let was = last.rsplit_once(" endobj % was ").map(|(_, was)| was);
            let numbers = was.and_then(|was| was.split_once(' '));
            let (num_there, gen_there) = numbers.unwrap_or_else(|| panic!("{label}: {last}"));
            let was = ObjRef::new(
                num_there.parse().expect("a number"),
                gen_there.parse().expect("a generation"),
            );
            were.insert(num, was);
        }
    }
    if are_alone {
        assert!(
            bytes[next..].starts_with(b"xref\n"),
            "{label}: then the table"
        );
    }
    were
}

/// What every object of `doc` is known by in its own file.
fn known_by(doc: &Document) -> BTreeMap<u32, ObjRef> {
    let entries = doc.cos().xref().iter();
    let known = entries.filter_map(|(num, entry)| match entry {
        XrefEntry::Offset { gen, .. } => Some((num, ObjRef::new(num, gen))),
        XrefEntry::InStream { .. } => Some((num, ObjRef::new(num, 0))),
        XrefEntry::Free { .. } => None,
    });
    known.collect()
}

/// Holds the normalised form of `source` to be its objects, each equal to the one it was and
/// on a line that says which; to be written so by either door; and to be its own.
#[track_caller]
fn normalised(source: &Source) {
    let options = WriteOptions::normalised();
    let label = format!("{}, normalised", source.name);
    let bytes = source.doc.editor().save(&options);
    let written = source.written(&label, bytes.clone());

    let (was, is) = (objects(&source.doc, IN_PLACE), objects(&written, IN_PLACE));
    assert!(!was.is_empty(), "{label}");
    // The parameters of a linearized file are written with nothing in them.
    let nothing = Numbered {
        value: "<< >> ".to_string(),
        data: None,
    };
    for (num, object) in &is {
        let it_was = was.get(num).unwrap_or(&nothing);
        assert!(
            object == it_was,
            "{label}: {num} is {object:?}, and was {it_was:?}"
        );
    }
    assert!(was.keys().all(|num| is.contains_key(num)), "{label}");
    same_trailer(&label, &source.doc, &written, IN_PLACE);

    let known = known_by(&source.doc);
    let were = lines(&label, &bytes, &written, (0, true));
    assert!(
        is.keys().all(|num| were.get(num) == known.get(num)),
        "{label}: {were:?}"
    );

    // A second time there is nothing left to do, but to say that every object was at
    // generation zero.
    let mut once = String::from_utf8_lossy(&bytes).into_owned();
    for was in were.values().filter(|was| was.gen != 0) {
        let said = format!(" endobj % was {} {}\n", was.num, was.gen);
        assert_eq!(once.matches(&said).count(), 1, "{label}: {said}");
        once = once.replace(&said, &format!(" endobj % was {} 0\n", was.num));
    }
    let again = written.editor().save(&options);
    assert!(
        String::from_utf8_lossy(&again) == once,
        "{label}: once more"
    );

    // The facade's own door, which writes the samples of images too.
    let options = SaveOptions {
        write: options,
        fonts: FontPolicy::Keep,
        ..SaveOptions::default()
    };
    let label = format!("{}, normalised with its images", source.name);
    let bytes = save(&mut source.doc.editor(), &options).bytes;
    let written = source.written(&label, bytes.clone());
    lines(&label, &bytes, &written, (0, true));
    let coded = streams(&source.doc);
    let is_an_image = |num: &u32| {
        const CODECS: [&str; 6] = [
            "DCTDecode",
            "DCT",
            "JPXDecode",
            "JBIG2Decode",
            "CCITTFaxDecode",
            "CCF",
        ];
        let last = coded.get(num).and_then(|stream| stream.filters.last());
        last.is_some_and(|last| CODECS.contains(&last.as_str()))
    };
    let mut images = 0;
    for (num, object) in objects(&written, IN_PLACE) {
        let it_was = was.get(&num).unwrap_or(&nothing);
        if is_an_image(&num) {
            images += 1;
        } else {
            assert!(
                object == *it_was,
                "{label}: {num} is {object:?}, and was {it_was:?}"
            );
        }
    }
    if images > 0 {
        assert!(
            shown_at(&written, 96.0) == shown_at(&source.doc, 96.0),
            "{label}: its pages"
        );
    }
}

/// **Every committed document has its objects a line each in the normalised form, and reads
/// again as the objects it had**: the encrypted, the damaged and the converted among them.
#[test]
fn every_committed_document_is_the_same_objects_a_line_each() {
    for name in committed() {
        normalised(&Source::open(&name));
    }
}

/// **So does a file of what is easily mistaken**: strings and data that look like comments
/// and like the ends of objects, line ends and bytes of every kind in strings, names of any
/// bytes, reals of any size, filters that cannot be undone, an object at another generation;
/// and one whose objects come in object streams. Encrypted, each is what it was.
#[test]
fn what_is_easily_mistaken_reads_again_as_it_was() {
    for (name, bytes) in [
        ("odd values", odd_support::odd()),
        ("objects in streams", packed_support::packed()),
    ] {
        let source = Source::of(name, bytes);
        normalised(&source);

        let options = WriteOptions {
            encryption: Some(Encryption {
                user_password: "user".to_string(),
                owner_password: "owner".to_string(),
                permissions: -4,
                entropy: [7; 48],
            }),
            object_streams: true,
            compress: true,
            ..WriteOptions::default()
        };
        let sealed = source.doc.editor().save(&options);
        normalised(&source.rewritten("encrypted", sealed, Some("user")));
    }
}

/// **The odd file's lines, as they are read**: nothing of a value is left out or guessed, and
/// what looks like a comment is told from the one that is by where it stands, the last on its
/// line.
#[test]
fn a_line_says_all_that_there_is() {
    let input = odd_support::odd();
    let document = Document::open(input.clone()).expect("it opens");
    let bytes = document.editor().save(&WriteOptions::normalised());
    rewritten("the odd file's lines", input, &bytes);
    let text = String::from_utf8_lossy(&bytes);
    for line in [
        "1 0 obj << /Type /Catalog /Pages 2 0 R /Odd 5 0 R \
         /Kept [6 0 R 7 0 R 8 0 R 9 0 R 40 0 R] >> endobj % was 1 0",
        "3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100.0] /Resources \
         << /Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >> >> \
         /Contents 4 0 R >> endobj % was 3 0",
        "4 0 obj << /Length 86 >> stream",
        r"5 0 obj [(% was 9 9) (endobj % was 1 0) (a\r\nb) (one\ntwo\nthree\nfour) (tab\tand \(one\) \(two\)) (\000\0011\377\b\f) (\000\177\200\377) (back\\slash) () <0A0D25> <> (goes on) /A#20B /#25#20was /Caf#C3#A9 /p#28 / /n#23 /K 5.0 5.0 -0.5 7 7 -0.0 0.12345678901234568 595.2755905511812 90271859097.674264 1234567890123 0.00000000000000000001 123456789012345680000000000000.0 true false null << /K null /L [] /M <<>> /N [[(a) /B] << /C 1.0 >>] >>] endobj % was 5 0",
        "6 0 obj << /Filter /Mystery /Length 9 >> stream",
        "9 0 obj << /Of 5 0 R /And [9 0 R (three)] >> endobj % was 9 3",
    ] {
        assert!(
            text.lines().any(|has| has == line),
            "{line}\n\nis not in\n\n{text}"
        );
    }
}

/// **A file laid out for its first page says what each object was**, where every one has
/// another number: put back under those, they are the objects the document has. What the
/// writer adds says nothing.
#[test]
fn a_linearized_file_says_what_each_object_was() {
    for name in [
        "testdata/outline-3level.pdf",
        "testdata/form-fields.pdf",
        #[cfg(feature = "xps")]
        "crates/tinker-pdf/tests/xps/wpf-three-pages.xps",
    ] {
        let source = Source::open(name);
        let options = WriteOptions {
            linearize: true,
            ..WriteOptions::normalised()
        };
        let label = format!("{name}, linearized");
        let bytes = source.doc.editor().save(&options);
        let written = source.written(&label, bytes.clone());
        let begins = String::from_utf8_lossy(&bytes[..200]).into_owned();
        assert!(
            begins.contains(" 0 obj << /Linearized 1 "),
            "{label}: {begins}"
        );

        let were = lines(&label, &bytes, &written, (0, false));
        let known = known_by(&source.doc);
        assert!(
            were.values().all(|was| known.get(&was.num) == Some(was)),
            "{label}"
        );
        let moved = |num: u32| were.get(&num).map_or(u32::MAX, |was| was.num);
        let mut is = objects(&written, &moved);
        // The stream of hints, which no document has.
        assert!(is.remove(&u32::MAX).is_some(), "{label}");
        assert!(is == objects(&source.doc, IN_PLACE), "{label}");
        same_trailer(&label, &source.doc, &written, &moved);
    }
}

/// **An update has what it writes a line each too**, each object by what it was in the file
/// that is before it, and one the edit added by nothing.
#[test]
fn an_update_is_written_a_line_each() {
    let source = Source::of("odd values", odd_support::odd());
    let mut editor = source.doc.editor();
    let changed = ObjRef::new(9, 3);
    let dict = editor
        .get(changed)
        .and_then(|object| object.as_dict().cloned());
    assert!(editor.put_dict_stated(changed, dict.expect("its dictionary")));
    let added = editor.allocate();
    editor.put(added, Object::Int(1));
    let options = WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::normalised()
    };
    let bytes = editor.save(&options);
    let written = rewritten("an update a line each", &source.bytes, &bytes);
    let were = lines("an update", &bytes, &written, (source.bytes.len(), true));
    assert_eq!(were, BTreeMap::from([(9, changed)]));
    let text = String::from_utf8_lossy(&bytes);
    let line = "9 3 obj << /Of 5 0 R /And [9 3 R (three)] >> endobj % was 9 3\n";
    assert!(text.contains(line), "{text}");
    assert!(text.contains(&format!("{} 0 obj 1 endobj\n", added.num)));
}

/// The options that the form is made of are those it says it is, and no other.
#[test]
fn the_form_is_what_its_options_say() {
    let normalised = WriteOptions::normalised();
    assert!(normalised.undo_filters && normalised.original_numbers);
    assert_eq!(normalised.syntax, ObjectSyntax::Line);
    assert_eq!(normalised.mode, WriteMode::Rewrite);
    assert!(!normalised.compress && !normalised.object_streams && !normalised.linearize);
}
