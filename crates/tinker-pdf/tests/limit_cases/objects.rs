//! What each limit of the object layer stops: the syntax of a file, its parts, its scripts.

use std::sync::Arc;

use tinker_pdf::{
    CalcError, Document, ObjectChangeKind, OpenOptions, Script, ScriptError, ScriptPolicy,
    SliceSource, WarningKind,
};
use tinker_pdf_cos::{DocumentBuilder, ObjRef, WriteOptions};

use super::files::{object, one_page, pdf, stream, updated, with_objects};
use super::{opened, warned, Case};
use crate::written_support::{authored, rewritten};

/// Whether reading object 4 has `kind` said.
fn read_says(file: &[u8], options: &OpenOptions, kind: WarningKind) -> bool {
    let doc = opened(file, options);
    let _ = doc.cos().get(ObjRef::new(4, 0));
    warned(&doc, kind)
}

/// Whether decoding the stream that object 4 is has `kind` said.
fn decode_says(file: &[u8], options: &OpenOptions, kind: WarningKind) -> bool {
    let doc = opened(file, options);
    let _ = doc.cos().stream_decoded(ObjRef::new(4, 0));
    warned(&doc, kind)
}

/// An object stream of three objects, 5 to 7, as object 4, and a table that says so of the
/// first of them.
fn packed() -> Vec<u8> {
    let data = b"5 0 6 2 7 4 1 2 3 ";
    let mut file = with_objects(vec![stream("/Type /ObjStm /N 3 /First 12", data)]);
    let text = String::from_utf8_lossy(&file).into_owned();
    let previous = text.rfind("xref\n0").expect("the table is there");
    let at = file.len();
    let rows = [2u8, 0, 4, 0, 1, (at >> 8) as u8, at as u8, 0];
    let dict =
        format!("/Type /XRef /Size 9 /W [1 2 1] /Index [5 1 8 1] /Root 1 0 R /Prev {previous}");
    file.extend_from_slice(b"8 0 obj\n");
    file.extend_from_slice(&stream(&dict, &rows));
    file.extend_from_slice(format!("\nendobj\nstartxref\n{at}\n%%EOF\n").as_bytes());
    file
}

/// A document whose cross-reference data are two streams, the second an update of the first.
fn in_two_streams() -> Vec<u8> {
    let file = with_objects(Vec::new());
    let table = file
        .windows(5)
        .position(|window| window == b"xref\n")
        .expect("the file has a table");
    let mut out = file[..table].to_vec();
    let offsets: Vec<usize> = (1..=3)
        .map(|num| {
            let header = format!("{num} 0 obj");
            let found = out
                .windows(header.len())
                .position(|w| w == header.as_bytes());
            found.expect("the object is there")
        })
        .collect();
    let mut previous = None;
    for num in [4usize, 5] {
        let at = out.len();
        let mut rows = vec![0u8, 0, 0, 0];
        for offset in offsets.iter().copied().chain([at]) {
            rows.extend([1, (offset >> 8) as u8, offset as u8, 0]);
        }
        let prev = previous.map_or(String::new(), |prev| format!("/Prev {prev}"));
        let index = format!("[0 4 {num} 1]");
        let dict = format!("/Type /XRef /Size 6 /W [1 2 1] /Index {index} /Root 1 0 R {prev}");
        out.extend_from_slice(format!("{num} 0 obj\n").as_bytes());
        out.extend_from_slice(&stream(&dict, &rows));
        out.extend_from_slice(format!("\nendobj\nstartxref\n{at}\n%%EOF\n").as_bytes());
        previous = Some(at);
    }
    out
}

/// `data` through so many run-length filters.
fn run_lengths(data: &[u8], times: usize) -> Vec<u8> {
    let names = "/RunLengthDecode ".repeat(times);
    let coded = (0..times).fold(data.to_vec(), |data, _| {
        let mut out = vec![u8::try_from(data.len() - 1).expect("one run holds it")];
        out.extend_from_slice(&data);
        out.push(128);
        out
    });
    with_objects(vec![stream(&format!("/Filter [{names}]"), &coded)])
}

/// Two pages, linearized, the second of several objects of its own.
fn linearized() -> Vec<u8> {
    let mut builder = DocumentBuilder::new();
    for nth in 0..3 {
        builder.add_page(200.0, 200.0, |page| {
            page.text(b"F1", 12.0, 20.0, 100.0, &format!("page {nth}"));
        });
    }
    let bytes = builder.finish();
    let doc = authored("three pages", &bytes);
    let options = WriteOptions {
        linearize: true,
        ..WriteOptions::default()
    };
    let saved = doc.editor().save(&options);
    rewritten("three pages, linearized", &bytes, &saved);
    saved
}

fn hinted(file: &[u8], options: &OpenOptions) -> bool {
    let source = Arc::new(SliceSource::new(file.to_vec()));
    let doc = Document::open_streaming_with(source, options).expect("it opens");
    let _ = doc.page(1).map(|page| page.text());
    warned(&doc, WarningKind::LinearizedPageHintRejected)
}

/// So many pages under one node that is listed twice over.
fn listed_again(kids: usize, times: usize) -> Vec<u8> {
    let list = |num: usize, times: usize| format!("{num} 0 R ").repeat(times);
    let node = |kids: String| object(format!("<< /Type /Pages /Kids [{kids}] >>"));
    pdf(&[
        object("<< /Type /Catalog /Pages 2 0 R >>"),
        node(list(3, times)),
        node(list(4, kids)),
        object("<< /Type /Page /MediaBox [0 0 9 9] >>"),
    ])
}

/// A tree of names of two leaves, the first of `entries`.
fn names(entries: usize) -> Vec<u8> {
    let pairs = "(a) 1 ".repeat(entries);
    one_page(
        "/Names << /Dests 4 0 R >>",
        "",
        vec![
            object("<< /Kids [5 0 R 6 0 R] >>"),
            object(format!("<< /Names [{pairs}] >>")),
            object("<< /Names [(z) 2] >>"),
        ],
    )
}

fn names_cut(file: &[u8], options: &OpenOptions) -> bool {
    let doc = opened(file, options);
    let tree = tinker_pdf_cos::Object::Ref(ObjRef::new(4, 0));
    let _ = tinker_pdf_cos::trees::name_tree_of(doc.cos(), &tree);
    warned(&doc, WarningKind::TreeTruncated)
}

/// A page whose link has `quads` quadrilaterals.
fn link(quads: usize) -> Vec<u8> {
    let quad = "10 20 20 20 10 10 20 10 ".repeat(quads);
    let link = format!("<< /Subtype /Link /Rect [0 0 100 100] /QuadPoints [{quad}] >>");
    one_page("", &format!("/Annots [{link}]"), Vec::new())
}

/// A page that strokes a line with a pattern of `elements` that its graphics state has.
fn dashed(elements: usize) -> Vec<u8> {
    let dash = "3 ".repeat(elements);
    let resources = format!("/Resources << /ExtGState << /G << /D [[{dash}] 0] >> >> >>");
    let content = stream("", b"/G gs 10 10 m 100 10 l S");
    one_page("", &format!("{resources} /Contents 4 0 R"), vec![content])
}

fn is_solid(file: &[u8], options: &OpenOptions) -> bool {
    let doc = opened(file, options);
    let page = doc.page(0).expect("the page is there");
    let drawn = page.vector_data(&tinker_pdf::VectorOptions::default());
    let line = drawn.items.first().expect("the line is drawn");
    line.line.as_ref().expect("it is stroked").dashes.is_empty()
}

/// Two revisions of an object that differ in `places`.
fn changed(places: usize) -> Vec<u8> {
    let array = |value: &str| object(format!("[{}]", format!("{value} ").repeat(places)));
    let mut file = with_objects(vec![array("1")]);
    let at = file.len();
    let marker = b"startxref\n";
    let table = file
        .windows(marker.len())
        .rposition(|window| window == marker)
        .expect("the file says where its table is");
    let previous: String = file[table + marker.len()..]
        .iter()
        .map(|byte| char::from(*byte))
        .take_while(char::is_ascii_digit)
        .collect();
    file.extend_from_slice(b"4 0 obj\n");
    file.extend_from_slice(&array("2"));
    file.extend_from_slice(b"\nendobj\n");
    let update = file.len();
    file.extend_from_slice(
        format!(
            "xref\n4 1\n{at:010} 00000 n \ntrailer\n<< /Size 5 /Root 1 0 R /Prev {previous} >>\n\
             startxref\n{update}\n%%EOF\n"
        )
        .as_bytes(),
    );
    file
}

fn places_told(file: &[u8], options: &OpenOptions) -> usize {
    let doc = opened(file, options);
    let changes = doc.revision_changes(1, 2).expect("both revisions read");
    match &changes.objects[..] {
        [change] => match &change.kind {
            ObjectChangeKind::Changed(places) => places.len(),
            other => panic!("the object changed: {other:?}"),
        },
        others => panic!("one object changed: {others:?}"),
    }
}

/// Two revisions of a document in which every one of many references names another object
/// than it did, one of `OBJECTS` long ones that differ in their last entry alone, so that
/// what each names is held against what it named.
fn moved() -> Vec<u8> {
    const OBJECTS: usize = 30;
    let entries: String = (0..150).map(|key| format!("/K{key} {key} ")).collect();
    let long = |last: usize| object(format!("<< {entries} /Last {last} >>"));
    let naming = |first: usize| {
        let pairs = (0..OBJECTS * OBJECTS).map(move |nth| (nth, first));
        pairs.map(|(nth, first)| {
            let at = match first {
                0 => 4 + nth % OBJECTS,
                _ => 4 + OBJECTS + nth / OBJECTS,
            };
            object(format!("<< /At {at} 0 R >>"))
        })
    };
    let mut objects: Vec<Vec<u8>> = (0..OBJECTS).map(long).collect();
    objects.extend((0..OBJECTS).map(|nth| long(OBJECTS + nth)));
    objects.extend(naming(0));
    let mut file = with_objects(objects);
    let previous = {
        let marker = b"startxref\n";
        let at = file.windows(marker.len()).rposition(|w| w == marker);
        let said = &file[at.expect("the file says where its table is") + marker.len()..];
        let digits = said.iter().take_while(|byte| byte.is_ascii_digit());
        digits.map(|byte| char::from(*byte)).collect::<String>()
    };
    let first = 4 + 2 * OBJECTS;
    let mut rows = String::new();
    for (nth, body) in naming(1).enumerate() {
        rows.push_str(&format!("{:010} 00000 n \n", file.len()));
        file.extend_from_slice(format!("{} 0 obj\n", first + nth).as_bytes());
        file.extend_from_slice(&body);
        file.extend_from_slice(b"\nendobj\n");
    }
    let update = file.len();
    let (count, size) = (OBJECTS * OBJECTS, first + OBJECTS * OBJECTS);
    file.extend_from_slice(
        format!(
            "xref\n{first} {count}\n{rows}trailer\n<< /Size {size} /Root 1 0 R /Prev {previous} \
             >>\nstartxref\n{update}\n%%EOF\n"
        )
        .as_bytes(),
    );
    file
}

fn is_told_no_place(file: &[u8], options: &OpenOptions) -> bool {
    let doc = opened(file, options);
    let changes = doc.revision_changes(1, 2).expect("both revisions read");
    assert!(!changes.objects.is_empty(), "the references changed");
    changes.objects.iter().any(|change| match &change.kind {
        ObjectChangeKind::Changed(places) => places.iter().any(|place| place.path.len() < 2),
        other => panic!("each changed: {other:?}"),
    })
}

/// A form of one text field for each of `scripts`, which calculates it, and `document`
/// among the scripts of the document.
fn form(scripts: &[String], document: &str) -> Vec<u8> {
    let fields: String = (0..scripts.len())
        .map(|nth| format!("{} 0 R ", 4 + nth))
        .collect();
    let names = match document {
        "" => String::new(),
        script => format!(
            "/Names << /JavaScript << /Names [(a) << /S /JavaScript /JS ({script}) >>] >> >>"
        ),
    };
    let field = |(nth, script): (usize, &String)| {
        object(format!(
            "<< /FT /Tx /T (f{nth}) /V (0) /Subtype /Widget /Rect [0 0 50 20] \
             /AA << /C << /S /JavaScript /JS ({script}) >> >> >>"
        ))
    };
    one_page(
        &format!("/AcroForm << /Fields [{fields}] /CO [{fields}] >> {names}"),
        "",
        scripts.iter().enumerate().map(field).collect(),
    )
}

fn calculating(script: &str) -> Vec<u8> {
    form(&[script.to_owned()], "")
}

/// Why the form of the document could not be calculated.
fn refused(file: &[u8], options: &OpenOptions) -> Option<CalcError> {
    let doc = opened(file, options);
    let policy = ScriptPolicy::default().allow(tinker_pdf::Trigger::Document);
    doc.editor().recalculate_under(policy).err()
}

fn is_refused_for(file: &[u8], options: &OpenOptions, why: ScriptError) -> bool {
    match refused(file, options) {
        Some(CalcError::Script { reason, .. } | CalcError::DocumentScript { reason, .. }) => {
            assert_eq!(reason, why);
            true
        }
        Some(other) => panic!("{other:?}"),
        None => false,
    }
}

/// How many scripts of the form are longer than what is read.
fn oversize(file: &[u8], options: &OpenOptions) -> usize {
    let fields = opened(file, options).form_fields();
    let scripts = fields
        .iter()
        .filter_map(|field| field.scripts.calculate.as_ref());
    scripts
        .filter(|script| matches!(script, Script::Oversize(_)))
        .count()
}

/// What each limit of `tinker-pdf-cos` stops.
pub fn cases() -> Vec<Case> {
    use tinker_pdf_filters::Warning::OutputCapHit;
    let mut cases = vec![
        Case::lower(
            "objects.max_nest_depth",
            4,
            || with_objects(vec![object("[[[[[[1]]]]]]")]),
            |file, options| read_says(file, options, WarningKind::DepthCapHit),
        ),
        Case::lower(
            "objects.max_name_len",
            12,
            || with_objects(vec![object("/ANameOfTwentyFourLetters")]),
            |file, options| read_says(file, options, WarningKind::NameTruncated),
        ),
        Case::higher(
            "objects.max_name_len",
            8_192,
            || with_objects(vec![object(format!("/{}", "n".repeat(5_000)))]),
            |file, options| read_says(file, options, WarningKind::NameTruncated),
        ),
        Case::lower(
            "objects.max_array_len",
            4,
            || with_objects(vec![object("[1 2 3 4 5]")]),
            |file, options| read_says(file, options, WarningKind::ArrayCapHit),
        ),
        Case::lower(
            "objects.max_dict_entries",
            6,
            || with_objects(vec![object("<< /A 1 /B 2 /C 3 /D 4 /E 5 /F 6 /G 7 >>")]),
            |file, options| read_says(file, options, WarningKind::DictCapHit),
        ),
        Case::higher(
            "objects.max_dict_entries",
            8_192,
            || {
                let entries: String = (0..5_000).map(|key| format!("/K{key} {key} ")).collect();
                with_objects(vec![object(format!("<< {entries} >>"))])
            },
            |file, options| read_says(file, options, WarningKind::DictCapHit),
        ),
        Case::lower(
            "objects.max_warnings",
            4,
            || with_objects(vec![object(format!("[{}]", "/a#zz ".repeat(9)))]),
            |file, options| read_says(file, options, WarningKind::WarningCapReached),
        ),
        Case::higher(
            "objects.max_warnings",
            20_000,
            || with_objects(vec![object(format!("[{}]", "/a#zz ".repeat(11_000)))]),
            |file, options| read_says(file, options, WarningKind::WarningCapReached),
        ),
        Case::lower(
            "objects.max_xref_chain",
            2,
            || (0..3).fold(with_objects(Vec::new()), |file, _| updated(file)),
            |file, options| warned(&opened(file, options), WarningKind::XrefChainCapHit),
        ),
        Case::higher(
            "objects.max_xref_chain",
            5_000,
            || (0..4_100).fold(with_objects(Vec::new()), |file, _| updated(file)),
            |file, options| warned(&opened(file, options), WarningKind::XrefChainCapHit),
        ),
        Case::lower(
            "objects.max_xref_decoded",
            16,
            in_two_streams,
            |file, options| warned(&opened(file, options), WarningKind::XrefChainCapHit),
        ),
        Case::lower(
            "objects.max_resolve_depth",
            2,
            || {
                with_objects(vec![
                    object("5 0 R"),
                    object("6 0 R"),
                    object("7 0 R"),
                    object("1"),
                ])
            },
            |file, options| {
                let doc = opened(file, options);
                let first = tinker_pdf_cos::Object::Ref(ObjRef::new(4, 0));
                let read = doc.cos().resolve(&first).as_int();
                let is_stopped = warned(&doc, WarningKind::ResolveDepthCapHit);
                assert_eq!(read, (!is_stopped).then_some(1));
                is_stopped
            },
        ),
        Case::lower("objects.max_load_depth", 1, packed, |file, options| {
            let doc = opened(file, options);
            let read = doc.cos().get(ObjRef::new(5, 0));
            let read = read.expect("it is no stream").as_int();
            let is_stopped = warned(&doc, WarningKind::LoadDepthCapHit);
            assert_eq!(read, (!is_stopped).then_some(1));
            is_stopped
        }),
        Case::lower(
            "objects.max_decoded_stream",
            1_000,
            || {
                let data = tinker_pdf_filters::deflate(&[b' '; 5_000]);
                with_objects(vec![stream("/Filter /FlateDecode", &data)])
            },
            |file, options| decode_says(file, options, WarningKind::Filter(OutputCapHit)),
        ),
        Case::lower(
            "objects.max_filters",
            2,
            || run_lengths(b"three", 3),
            |file, options| decode_says(file, options, WarningKind::FilterUnknown),
        ),
        Case::higher(
            "objects.max_filters",
            40,
            || run_lengths(b"many", 33),
            |file, options| decode_says(file, options, WarningKind::FilterUnknown),
        ),
        Case::lower("objects.max_objstm_entries", 2, packed, |file, options| {
            let doc = opened(file, options);
            let _ = doc.cos().get(ObjRef::new(5, 0));
            warned(&doc, WarningKind::ObjStmPairsTruncated)
        }),
        Case::lower("objects.max_hinted_page_objects", 1, linearized, hinted),
    ];
    cases.extend(model());
    cases.extend(scripts());
    cases
}

fn model() -> Vec<Case> {
    vec![
        Case::lower(
            "model.max_pages",
            2,
            || listed_again(4, 1),
            |file, options| {
                let doc = opened(file, options);
                let pages = doc.page_count();
                let is_stopped = warned(&doc, WarningKind::PageTreeTruncated);
                assert_eq!(pages, if is_stopped { 2 } else { 4 });
                is_stopped
            },
        ),
        Case::lower(
            "model.max_kids_followed_again",
            3,
            || listed_again(4, 2),
            pages_cut,
        ),
        Case::higher(
            "model.max_kids_followed_again",
            1 << 19,
            || listed_again(1 << 10, (1 << 8) + 2),
            pages_cut,
        ),
        Case::lower(
            "model.max_page_content",
            40,
            || {
                let part = || stream("", b"0 0 10 10 re f % thirty bytes");
                one_page("", "/Contents [4 0 R 5 0 R]", vec![part(), part()])
            },
            |file, options| {
                let doc = opened(file, options);
                let _ = doc.page(0).map(|page| page.text());
                warned(&doc, WarningKind::ContentTruncated)
            },
        ),
        Case::lower("model.max_tree_entries", 2, || names(3), names_cut),
        Case::higher(
            "model.max_tree_entries",
            1 << 19,
            || names(1 << 18),
            names_cut,
        ),
        Case::lower(
            "model.max_label_bytes",
            9,
            || {
                let labels = "/PageLabels << /Nums [0 << /P (prefix-) /S /D >>] >>";
                let mut file = vec![
                    object(format!("<< /Type /Catalog /Pages 2 0 R {labels} >>")),
                    object("<< /Type /Pages /Kids [3 0 R 3 0 R] >>"),
                    object("<< /Type /Page /MediaBox [0 0 9 9] >>"),
                ];
                file.push(object("null"));
                pdf(&file)
            },
            |file, options| {
                let doc = opened(file, options);
                let _ = doc.page_labels();
                warned(&doc, WarningKind::PageLabelsTruncated)
            },
        ),
        Case::lower(
            "model.max_outline_bytes",
            6,
            || {
                one_page(
                    "/Outlines 4 0 R",
                    "",
                    vec![
                        object("<< /First 5 0 R /Last 6 0 R >>"),
                        object("<< /Title (four) /Next 6 0 R /Parent 4 0 R >>"),
                        object("<< /Title (five5) /Parent 4 0 R >>"),
                    ],
                )
            },
            |file, options| {
                let doc = opened(file, options);
                let entries = doc.outline().len();
                let is_stopped = warned(&doc, WarningKind::OutlineTruncated);
                assert_eq!(entries, if is_stopped { 1 } else { 2 });
                is_stopped
            },
        ),
        Case::lower(
            "model.max_attachment_text",
            6,
            || {
                let file = |name: &str| {
                    format!("({name}) << /Type /Filespec /F ({name}) /EF << /F 4 0 R >> >>")
                };
                let names = format!(
                    "/Names << /EmbeddedFiles << /Names [{} {}] >> >>",
                    file("a.txt"),
                    file("b.txt")
                );
                one_page(&names, "", vec![stream("/Type /EmbeddedFile", b"data")])
            },
            |file, options| opened(file, options).attachments().len() < 2,
        ),
        Case::lower(
            "model.max_link_areas",
            2,
            || link(3),
            |file, options| {
                let doc = opened(file, options);
                let areas = doc
                    .editor()
                    .link_regions(0)
                    .expect("the page is there")
                    .len();
                assert!([1, 3].contains(&areas), "{areas}");
                areas == 1
            },
        ),
        Case::lower(
            "model.max_field_bytes",
            2,
            || calculating("event.value = 1;"),
            |file, options| {
                let doc = opened(file, options);
                let _ = doc.form_fields();
                warned(&doc, WarningKind::FieldTreeTruncated)
            },
        ),
        Case::lower(
            "model.max_action_bytes",
            8,
            || {
                let link = "<< /Subtype /Link /Rect [0 0 9 9] /A << /S /URI /URI (https://example.com/) >> >>";
                one_page("", &format!("/Annots [{link}]"), Vec::new())
            },
            |file, options| {
                let doc = opened(file, options);
                let _ = doc.page(0).map(|page| page.links());
                warned(&doc, WarningKind::ActionsTruncated)
            },
        ),
        Case::lower("model.max_dash_elements", 2, || dashed(3), is_solid),
        Case::higher("model.max_dash_elements", 600, || dashed(513), is_solid),
        Case::lower(
            "model.max_object_differences",
            2,
            || changed(5),
            |file, options| places_told(file, options) < 5,
        ),
        Case::higher(
            "model.max_object_differences",
            90,
            || changed(80),
            |file, options| places_told(file, options) < 80,
        ),
        Case::lower("model.max_moved_compared", 0, moved, is_told_no_place),
    ]
}

fn pages_cut(file: &[u8], options: &OpenOptions) -> bool {
    let doc = opened(file, options);
    let _ = doc.page_count();
    warned(&doc, WarningKind::PageTreeTruncated)
}

fn scripts() -> Vec<Case> {
    let long = || calculating(&format!("event.value = 1; // {}", "x".repeat(70_000)));
    /// Eighty fields that one script of sixty thousand bytes calculates.
    fn shared() -> Vec<u8> {
        let fields: String = (5..85).map(|num| format!("{num} 0 R ")).collect();
        let mut more = vec![stream("", " ".repeat(60_000).as_bytes())];
        more.extend((5..85).map(|num| {
            object(format!(
                "<< /FT /Tx /T (f{num}) /AA << /C << /S /JavaScript /JS 4 0 R >> >> >>"
            ))
        }));
        one_page(&format!("/AcroForm << /Fields [{fields}] >>"), "", more)
    }
    const LOOP: &str = "var i = 0; while (i < 4000) { i = i + 1; } event.value = i;";
    vec![
        Case::lower(
            "scripts.max_script_len",
            10,
            || calculating("event.value = 1;"),
            |file, options| oversize(file, options) == 1,
        ),
        Case::higher("scripts.max_script_len", 100_000, long, |file, options| {
            oversize(file, options) == 1
        }),
        Case::lower(
            "scripts.max_script_total",
            20,
            || {
                form(
                    &["event.value = 1;".to_owned(), "event.value = 2;".to_owned()],
                    "",
                )
            },
            |file, options| oversize(file, options) == 1,
        ),
        Case::higher(
            "scripts.max_script_total",
            8 << 20,
            shared,
            |file, options| oversize(file, options) > 0,
        ),
        Case::lower(
            "scripts.max_script_depth",
            4,
            || calculating("event.value = [[[[1]]]];"),
            |file, options| match refused(file, options) {
                Some(CalcError::Script { reason, .. }) => reason == ScriptError::TooDeep,
                other => panic!("an array is no value of a field: {other:?}"),
            },
        ),
        Case::lower(
            "scripts.max_script_tokens",
            3,
            || calculating("event.value = 1;"),
            |file, options| is_refused_for(file, options, ScriptError::TooManyTokens),
        ),
        Case::higher(
            "scripts.max_script_tokens",
            1 << 15,
            || calculating(&format!("{} event.value = 1;", ";".repeat(17_000))),
            |file, options| is_refused_for(file, options, ScriptError::TooManyTokens),
        ),
        Case::lower(
            "scripts.max_script_steps",
            2,
            || calculating("event.value = 1;"),
            |file, options| is_refused_for(file, options, ScriptError::OutOfSteps),
        ),
        Case::higher(
            "scripts.max_script_steps",
            1 << 20,
            || calculating(LOOP),
            |file, options| is_refused_for(file, options, ScriptError::OutOfSteps),
        ),
        Case::lower(
            "scripts.max_calc_steps",
            2,
            || calculating("event.value = 1;"),
            |file, options| is_refused_for(file, options, ScriptError::OutOfSteps),
        ),
        Case::higher(
            "scripts.max_calc_steps",
            1 << 20,
            || {
                let script = LOOP.replace("4000", "1500");
                form(&vec![script; 20], "")
            },
            |file, options| is_refused_for(file, options, ScriptError::OutOfSteps),
        ),
        Case::lower(
            "scripts.max_script_string",
            3,
            || calculating("event.value = 'four';"),
            |file, options| is_refused_for(file, options, ScriptError::StringTooLong),
        ),
        Case::higher(
            "scripts.max_script_string",
            1 << 14,
            || {
                calculating(&format!(
                    "var s = '{}'; event.value = 1;",
                    "s".repeat(9_000)
                ))
            },
            |file, options| is_refused_for(file, options, ScriptError::StringTooLong),
        ),
        Case::lower(
            "scripts.max_script_array",
            2,
            || calculating("var a = [1, 2, 3]; event.value = 1;"),
            |file, options| is_refused_for(file, options, ScriptError::ArrayTooLong),
        ),
        Case::higher(
            "scripts.max_script_array",
            1 << 11,
            || {
                calculating(&format!(
                    "var a = [{} 1]; event.value = 1;",
                    "1, ".repeat(1_100)
                ))
            },
            |file, options| is_refused_for(file, options, ScriptError::ArrayTooLong),
        ),
        Case::lower(
            "scripts.max_script_vars",
            1,
            || calculating("var a = 1; var b = 2; event.value = a + b;"),
            |file, options| is_refused_for(file, options, ScriptError::TooManyVars),
        ),
        Case::higher(
            "scripts.max_script_vars",
            512,
            || {
                let vars: String = (0..300).map(|nth| format!("var v{nth} = 1; ")).collect();
                calculating(&format!("{vars} event.value = 1;"))
            },
            |file, options| is_refused_for(file, options, ScriptError::TooManyVars),
        ),
        Case::lower(
            "scripts.max_calc_fields",
            1,
            || {
                form(
                    &["event.value = 1;".to_owned(), "event.value = 2;".to_owned()],
                    "",
                )
            },
            has_too_many_fields,
        ),
        Case::lower(
            "scripts.max_script_functions",
            1,
            || {
                form(
                    &["event.value = b\\(\\);".to_owned()],
                    "function a\\(\\) { return 1; } function b\\(\\) { return 2; }",
                )
            },
            |file, options| is_refused_for(file, options, ScriptError::TooManyFunctions),
        ),
        Case::higher(
            "scripts.max_script_functions",
            512,
            || {
                let functions: String = (0..300)
                    .map(|nth| format!("function f{nth}\\(\\) {{ return 1; }} "))
                    .collect();
                form(&["event.value = f299\\(\\);".to_owned()], &functions)
            },
            |file, options| is_refused_for(file, options, ScriptError::TooManyFunctions),
        ),
    ]
}

fn has_too_many_fields(file: &[u8], options: &OpenOptions) -> bool {
    match refused(file, options) {
        Some(CalcError::TooManyFields(_)) => true,
        None => false,
        Some(other) => panic!("{other:?}"),
    }
}
