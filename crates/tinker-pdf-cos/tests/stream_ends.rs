//! Where the data of a stream end whose length does not lead to its `endstream`
//! (ISO 32000-1 7.3.8.2), which is told by the file and by nothing else: not by
//! whether its bytes are in one buffer, in segments or come from a source, not
//! by what was read before, and not by whether its tables are gone by or
//! discarded.

use std::sync::Arc;

use tinker_pdf_cos::{
    validate, CosDocument, DefectKind, LadderLevel, ObjRef, Object, ShreddedSource, SliceSource,
    WarningKind,
};

/// A file of objects that each stand behind the one before.
struct Written {
    bytes: Vec<u8>,
    /// Where each object begins, from the first on.
    offsets: Vec<usize>,
}

impl Written {
    /// `bodies` numbered from 1 on, each with all that stands behind its header.
    fn of(bodies: &[Vec<u8>]) -> Written {
        let mut own = Written {
            bytes: b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n".to_vec(),
            offsets: Vec::new(),
        };
        for body in bodies {
            own.add(body);
        }
        own
    }

    fn add(&mut self, body: &[u8]) {
        self.offsets.push(self.bytes.len());
        let num = self.offsets.len();
        self.bytes
            .extend_from_slice(format!("{num} 0 obj ").as_bytes());
        self.bytes.extend_from_slice(body);
    }

    /// The file under a table (7.5.4).
    fn under_a_table(mut self) -> Written {
        let (table, size) = (self.bytes.len(), self.offsets.len() + 1);
        let rows = self.offsets.iter().map(|at| format!("{at:010} 00000 n \n"));
        let end = format!(
            "xref\n0 {size}\n0000000000 65535 f \n{}trailer\n<< /Size {size} /Root 1 0 R >>\n\
             startxref\n{table}\n%%EOF\n",
            rows.collect::<String>()
        );
        self.bytes.extend_from_slice(end.as_bytes());
        self
    }

    /// The file under a cross-reference stream (7.5.8) that has lost its
    /// `endstream` too, and that says that it is `stated` bytes long. `packed`
    /// are the objects in the object stream `container`, by their numbers.
    fn under_a_stream(mut self, stated: &str, container: usize, packed: &[usize]) -> Written {
        let (table, own) = (self.bytes.len(), self.offsets.len() + 1);
        let size = packed.iter().max().map_or(own, |last| *last) + 1;
        let mut rows = Vec::new();
        for num in 0..size {
            let at = match num {
                0 => None,
                _ if num == own => Some(table),
                _ => self.offsets.get(num - 1).copied(),
            };
            let place = packed.iter().position(|of| *of == num);
            let (kind, at, third) = match (at, place) {
                (_, Some(place)) => (2, container, place),
                (Some(at), None) => (1, at, 0),
                (None, None) => (0, 0, 0),
            };
            rows.push(kind);
            rows.extend_from_slice(&u32::try_from(at).expect("a small file").to_be_bytes());
            rows.push(u8::try_from(third).expect("a few of them"));
        }
        let head = format!(
            "{own} 0 obj << /Type /XRef /W [1 4 1] /Size {size} /Root 1 0 R {stated} >> stream\n"
        );
        self.bytes.extend_from_slice(head.as_bytes());
        self.bytes.extend_from_slice(&rows);
        let end = format!("\nendobj\nstartxref\n{table}\n%%EOF\n");
        self.bytes.extend_from_slice(end.as_bytes());
        self
    }
}

/// A file that a stream holds: it has objects that the one around it has too,
/// and streams that have each their `endstream`.
const A_FILE: &[u8] = b"%PDF-1.4\n1 0 obj << /Type /Catalog /Pages 2 0 R /Of /Within >> endobj\n\
    2 0 obj << /Type /Pages /Kids [] /Count 0 >> endobj\n\
    3 0 obj << /Length 1 >> stream\nx\nendstream endobj\n\
    4 0 obj << /Length 2 >> stream\nyz\nendstream endobj\n\
    trailer << /Root 1 0 R >>\n%%EOF\n";

/// What is wrong of the length of a stream, where it is not what its data are.
#[derive(Clone, Copy, PartialEq)]
enum Of {
    /// Nothing is.
    Sound,
    /// It does not lead to its `endstream`.
    Lying,
    /// It has lost that.
    Lost,
}

/// What stands behind the header of an object, and the data that it has, if it
/// is a stream, with what is wrong of its length.
type Body = (Vec<u8>, Option<(Vec<u8>, Of)>);

/// The objects of a file.
fn objects() -> Vec<Body> {
    let stream = |entries: &str, data: &[u8], end: &str| {
        let mut out = format!("<< {entries} >> stream\n").into_bytes();
        out.extend_from_slice(data);
        out.extend_from_slice(end.as_bytes());
        out
    };
    let own = "\nendstream\nendobj\n";
    let lost = "\nendobj\n";
    let long = [b"(a line of it) Tj\n".repeat(600), b"ET".to_vec()].concat();
    let words = b"(7 0 obj) Tj\n(endobj) Tj\nendobj\n8 0 obj << /A 1 >> endobj".to_vec();
    let sound = b"9 0 obj << >> stream\nendstream endobj\nq Q".to_vec();
    let of_a_length = |data: &[u8], end: &str| {
        let entries = format!("/Length {}", data.len());
        stream(&entries, data, end)
    };
    vec![
        (
            b"<< /Type /Catalog /Pages 2 0 R >>\nendobj\n".to_vec(),
            None,
        ),
        (
            b"<< /Type /Pages /Kids [] /Count 0 >>\nendobj\n".to_vec(),
            None,
        ),
        // One that later streams with their own are behind, and one that is long.
        (
            stream("/Length 900", b"BT (one) Tj ET", lost),
            Some((b"BT (one) Tj ET".to_vec(), Of::Lost)),
        ),
        (b"(a text)\nendobj\n".to_vec(), None),
        (
            stream("/Length 5", &long, lost),
            Some((long.clone(), Of::Lost)),
        ),
        // One whose length is right, that ends in an end of line of its own.
        (
            of_a_length(b"right\n", "endobj\n"),
            Some((b"right\n".to_vec(), Of::Lost)),
        ),
        // Data that look like objects.
        (
            stream("/Length 7", &words, own),
            Some((words.clone(), Of::Lying)),
        ),
        (of_a_length(&sound, own), Some((sound.clone(), Of::Sound))),
        (
            stream("/Length 88888", A_FILE, own),
            Some((A_FILE.to_vec(), Of::Lying)),
        ),
        // One that the next object begins right behind.
        (
            stream("", b"neither", "\n"),
            Some((b"neither\n".to_vec(), Of::Lost)),
        ),
        (
            stream("/Length 0 /Kind /Later", b"later", own),
            Some((b"later".to_vec(), Of::Lying)),
        ),
        // The last of the file.
        (
            stream("/Length 11111", b"the last", lost),
            Some((b"the last".to_vec(), Of::Lost)),
        ),
    ]
}

fn bodies() -> Vec<Vec<u8>> {
    objects().into_iter().map(|(body, _)| body).collect()
}

/// What `doc` has of the objects 1 to `last`: each spelled out, and its data.
fn read(doc: &CosDocument, last: usize) -> Vec<(String, Option<Vec<u8>>)> {
    let one = |num: usize| {
        let r = ObjRef::new(num as u32, 0);
        let object = doc.get(r).expect("it reads");
        let told = match &*object {
            Object::Stream(stream) => format!("{:?}", stream.dict),
            other => format!("{other:?}"),
        };
        let is_a_stream = matches!(&*object, Object::Stream(_));
        (
            told,
            is_a_stream.then(|| doc.stream_raw(r).expect("its data")),
        )
    };
    (1..=last).map(one).collect()
}

/// What was said of where the streams end, by their numbers.
fn said(doc: &CosDocument) -> Vec<(u32, WarningKind)> {
    let of_an_end = |kind: &WarningKind| {
        matches!(
            kind,
            WarningKind::StreamLengthRecovered { .. } | WarningKind::StreamEndstreamMissing
        )
    };
    let warnings = doc.warnings().into_iter();
    let ends = warnings.filter(|warning| of_an_end(&warning.kind));
    let mut said: Vec<_> = ends
        .filter_map(|warning| Some((warning.object?.num, warning.kind)))
        .collect();
    said.sort_by_key(|(num, _)| *num);
    said
}

/// `bytes` opened in every way that they are had in, with its name.
fn opened(bytes: &[u8]) -> Vec<(String, CosDocument)> {
    let source = || SliceSource::new(bytes.to_vec());
    let mut out = vec![
        ("a buffer".to_string(), CosDocument::open(bytes.to_vec())),
        (
            "a source".to_string(),
            CosDocument::open_source(Arc::new(source())),
        ),
        (
            "a byte at a time".to_string(),
            CosDocument::open_source(Arc::new(ShreddedSource::new(source()))),
        ),
    ];
    for at in (1..bytes.len()).step_by(bytes.len() / 23) {
        let (first, second) = bytes.split_at(at);
        out.push((
            format!("two segments, {at}"),
            CosDocument::open_appended(first, second),
        ));
    }
    out.into_iter()
        .map(|(how, doc)| (how, doc.expect("it opens")))
        .collect()
}

/// **A stream ends where the file has it end, however its bytes are had**: at
/// its own `endstream` whatever its data look like, and where it has lost that,
/// where its object ends, and never at a later stream's.
#[test]
fn a_stream_ends_in_one_place_however_its_bytes_are_had() {
    let objects = objects();
    // The container, the cross-reference stream, and the two in the container.
    let container = objects.len() + 1;
    let packed = [container + 2, container + 3];
    let members = format!("{} 0 {} 7 (first) [1 2 3]", packed[0], packed[1]);
    let first = members.find('(').expect("it is there");
    let container_of =
        format!("<< /Type /ObjStm /N 2 /First {first} /Length 4 >> stream\n{members}\nendobj\n");
    let mut in_a_stream = bodies();
    in_a_stream.push(container_of.into_bytes());
    let size = 6 * (packed[1] + 1);
    for (name, written) in [
        ("a table", Written::of(&bodies()).under_a_table()),
        (
            "a stream",
            Written::of(&in_a_stream).under_a_stream(
                &format!("/Length {size}"),
                container,
                &packed,
            ),
        ),
        (
            "a stream that lies",
            Written::of(&in_a_stream).under_a_stream("/Length 9", container, &packed),
        ),
        (
            "a stream with no length",
            Written::of(&in_a_stream).under_a_stream("", container, &packed),
        ),
    ] {
        for (how, doc) in opened(&written.bytes) {
            let of = format!("under {name}, from {how}");
            assert_eq!(doc.ladder_level(), LadderLevel::Trust, "{of}");
            let found = read(&doc, objects.len());
            for (index, (_, expected)) in objects.iter().enumerate() {
                let data = expected.as_ref().map(|(data, _)| data);
                assert_eq!(found[index].1.as_ref(), data, "{} {of}", index + 1);
            }
            let wrong = objects.iter().enumerate();
            let wrong = wrong.filter_map(|(index, (_, data))| Some((index, data.as_ref()?.1)));
            let expected: Vec<u32> = wrong
                .filter(|(_, wrong)| *wrong != Of::Sound)
                .map(|(index, _)| index as u32 + 1)
                .collect();
            let told: Vec<u32> = said(&doc).into_iter().map(|(num, _)| num).collect();
            let told: Vec<u32> = told.into_iter().filter(|num| *num <= 12).collect();
            assert_eq!(told, expected, "{of}");
            // What the container that has lost its end holds is all there.
            if name != "a table" {
                let [text, array] = packed.map(|num| {
                    let member = doc.get(ObjRef::new(num as u32, 0));
                    member.expect("it reads")
                });
                let text = matches!(&*text, Object::String(text) if text.bytes == b"first");
                let array = matches!(&*array, Object::Array(items) if items.len() == 3);
                assert!(text && array, "{of}");
            }
        }
    }
}

/// **A cross-reference stream is read whole however long it is**, where its
/// length does not say it: in as many bytes of a source as it takes to come to
/// its end, and not in as many as were guessed.
#[test]
fn a_long_cross_reference_stream_ends_where_the_file_has_it_end() {
    // Two objects, two thousand numbers that are free, one more object and the
    // stream itself.
    const LAST: usize = 2_003;
    for (stated, end) in [
        ("", "\nendobj\n"),
        ("/Length 7", "\nendobj\n"),
        ("/Length 99999", "\nendstream\nendobj\n"),
        ("/Length 7", "\n"),
    ] {
        let mut bytes = b"%PDF-1.7\n".to_vec();
        let mut offsets = vec![0; LAST + 2];
        for (num, body) in [
            (1, "<< /Type /Catalog /Pages 2 0 R >>"),
            (2, "<< /Type /Pages /Kids [] /Count 0 >>"),
            (LAST, "(the last)"),
        ] {
            offsets[num] = bytes.len();
            bytes.extend_from_slice(format!("{num} 0 obj {body} endobj\n").as_bytes());
        }
        let table = bytes.len();
        offsets[LAST + 1] = table;
        let (own, size) = (LAST + 1, LAST + 2);
        let head = format!(
            "{own} 0 obj << /Type /XRef /W [1 4 1] /Size {size} /Root 1 0 R {stated} >> stream\n"
        );
        bytes.extend_from_slice(head.as_bytes());
        for at in offsets {
            bytes.push(u8::from(at > 0));
            bytes.extend_from_slice(&u32::try_from(at).expect("a small file").to_be_bytes());
            bytes.push(0);
        }
        bytes.extend_from_slice(format!("{end}startxref\n{table}\n%%EOF\n").as_bytes());
        for (how, doc) in opened(&bytes) {
            let of = format!("{stated:?}, {end:?}, from {how}");
            assert_eq!(doc.ladder_level(), LadderLevel::Trust, "{of}");
            let last = doc.get(ObjRef::new(LAST as u32, 0)).expect("it reads");
            let is_it = matches!(&*last, Object::String(text) if text.bytes == b"the last");
            assert!(is_it, "{of}: {last:?}");
        }
    }
}

/// **The strict validator has it end there too**: the defect of a length that
/// does not lead to the `endstream` says where that is, and that there is none
/// where it is a later stream's.
#[test]
fn the_validator_has_a_stream_end_in_the_same_place() {
    let written = Written::of(&bodies()).under_a_table();
    for (how, doc) in opened(&written.bytes) {
        let defects = validate(&doc);
        for (index, (_, expected)) in objects().into_iter().enumerate() {
            let num = index as u32 + 1;
            let of = |defect: &&tinker_pdf_cos::Defect| {
                defect.object.is_some_and(|object| object.num == num)
            };
            let found = defects
                .iter()
                .filter(of)
                .find_map(|defect| match defect.kind {
                    DefectKind::StreamLengthNotExact { actual, .. } => Some(actual),
                    _ => None,
                });
            // The word stands behind one end of line.
            let expected = expected.and_then(|(data, wrong)| match wrong {
                Of::Sound => None,
                Of::Lying => Some(Some(data.len() as u64 + 1)),
                Of::Lost => Some(None),
            });
            // One that states no length has another defect.
            if num != 10 {
                assert_eq!(found, expected, "{num}, from {how}");
            }
        }
    }
}

/// **A repair has it end there, and finds every object behind it**: in a file
/// repaired whatever its table says, and in one whose tables lead nowhere.
#[test]
fn a_repair_has_a_stream_end_in_the_same_place_and_finds_what_is_behind_it() {
    let written = Written::of(&bodies()).under_a_table();
    let last = written.offsets.len();
    let buffered = CosDocument::open(written.bytes.clone()).expect("it opens");
    let expected = read(&buffered, last);
    let mut astray = written.bytes.clone();
    let at = astray
        .windows(9)
        .rposition(|word| word == b"startxref")
        .expect("it is there");
    astray.truncate(at);
    astray.extend_from_slice(b"startxref\n7\n%%EOF\n");
    for (how, doc) in opened(&written.bytes).into_iter().take(4) {
        let repaired = doc.repaired().expect("it is repaired");
        assert_eq!(read(&repaired, last), expected, "repaired, from {how}");
    }
    for (how, doc) in opened(&astray).into_iter().take(4) {
        assert_eq!(doc.ladder_level(), LadderLevel::Rescan, "{how}");
        assert_eq!(read(&doc, last), expected, "with no table, from {how}");
        assert_eq!(said(&doc), said(&buffered), "with no table, from {how}");
    }
}

/// **A document that is reopened has it end where a full open of the same bytes
/// does**, though the look for the end goes on into what was appended.
#[test]
fn a_reopened_document_has_a_stream_end_in_the_same_place() {
    // Of the last one of these a look comes to the end of the file, and one that
    // has the update too to the first object in that.
    let mut open_ended = bodies();
    open_ended.push(b"<< /Length 3 >> stream\nof the end\n".to_vec());
    for bodies in [bodies(), open_ended] {
        let written = Written::of(&bodies).under_a_table();
        let (long, size) = (written.bytes.len(), written.offsets.len() + 1);
        let table = written
            .bytes
            .windows(9)
            .rposition(|word| word == b"startxref");
        let table = &written.bytes[table.expect("it is there") + 10..];
        let table = String::from_utf8_lossy(table);
        let table = table.lines().next().expect("a number").to_string();
        let mut update = format!("{size} 0 obj << /Length 3 >> stream\nnew\nendstream endobj\n");
        let at = long + update.len();
        update.push_str(&format!(
            "xref\n{size} 1\n{long:010} 00000 n \ntrailer\n<< /Size {} /Root 1 0 R /Prev {table} \
             >>\nstartxref\n{at}\n%%EOF\n",
            size + 1
        ));
        let joined = [written.bytes.as_slice(), update.as_bytes()].concat();
        let whole = CosDocument::open(joined.clone()).expect("it opens");
        let expected = (read(&whole, size), said(&whole));
        for (how, base) in opened(&written.bytes).into_iter().take(4) {
            // What the base had read before is no matter.
            for is_read_before in [false, true] {
                let base = match how.as_str() {
                    "a source" => {
                        CosDocument::open_source(Arc::new(SliceSource::new(written.bytes.clone())))
                            .expect("it opens")
                    }
                    _ => CosDocument::open(base.bytes().to_vec()).expect("it opens"),
                };
                if is_read_before {
                    read(&base, size - 1);
                }
                let reopened = CosDocument::reopen(&Arc::new(base), update.as_bytes().to_vec());
                let reopened = reopened.expect("it is reopened");
                let doc = reopened.document;
                assert_eq!(doc.ladder_level(), LadderLevel::Trust, "{how}");
                assert_eq!(read(&doc, size), expected.0, "{how}, {is_read_before}");
            }
        }
        for (how, doc) in opened(&joined) {
            assert_eq!((read(&doc, size), said(&doc)), expected, "joined, {how}");
        }
    }
}
