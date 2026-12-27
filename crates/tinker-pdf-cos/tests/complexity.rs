//! Size-scaling complexity tests for the COS parser
//! (`docs/design/resource-exhaustion.md`, "The size-scaling law").
//!
//! Each shape is a document this file writes at a size n and at four times
//! n, opened and read whole through the counted doors,
//! `CosDocument::open_counted`, `CosDocument::get_counted` and, for streams,
//! `CosDocument::stream_decoded_counted`, whose tally is
//! MS-01's: the tokens the lexer produced, the cross-reference entries read,
//! the objects parsed and the bytes that were looked through. The law is
//! the design's: the work at 4 n is at most 1.1 × 4 times the work at n, for a
//! parser that reads each element a bounded number of times. A quadratic
//! shape costs sixteen times as much and an n¹·⁵ one eight.
//!
//! Every shape is held to what it is as well as to what it costs: each object
//! reads back as written, through the counted and the uncounted doors alike,
//! and the document opens on the rung of the ladder the shape is about. No
//! clock is read anywhere here; a count is the same on every target.

use std::sync::{Arc, Weak};

use tinker_pdf_cos::limits::MAX_WARNINGS;
use tinker_pdf_cos::{
    validate_counted, Accountant, CosDocument, DefectKind, LadderLevel, ObjRef, Object, PdfString,
    SliceSource, Stats, Work,
};

/// Four times the size: the factor the law is stated for.
const K: u64 = 4;

/// What one shape cost at one size, and what it read.
struct Measured {
    stats: Stats,
    objects: Vec<Arc<Object>>,
}

/// Opens `file` through the counted doors, reads `objects`, and checks the
/// uncounted doors answer the same.
fn measure(file: &[u8], objects: &[u32], ladder: LadderLevel) -> Measured {
    let work = Work::new();
    let doc = CosDocument::open_counted(file.to_vec(), &work).expect("the shape opens");
    assert_eq!(doc.ladder_level(), ladder, "the shape opens on its rung");
    let read: Vec<Arc<Object>> = objects
        .iter()
        .map(|&num| {
            doc.get_counted(ObjRef::new(num, 0), &work)
                .expect("an object reads")
        })
        .collect();
    let plain = CosDocument::open(file.to_vec()).expect("the shape opens uncounted");
    assert_eq!(plain.ladder_level(), ladder);
    for (&num, counted) in objects.iter().zip(&read) {
        let uncounted = plain.get(ObjRef::new(num, 0)).expect("an object reads");
        assert_eq!(
            &uncounted, counted,
            "object {num} reads alike through both doors"
        );
    }
    Measured {
        stats: work.stats(),
        objects: read,
    }
}

/// The law, with both figures in the failure.
fn holds_the_law(shape: &str, small: &Measured, large: &Measured) {
    let (n, kn) = (small.stats.work(), large.stats.work());
    println!("  {shape:14} work at n {n:>9}  at 4n {kn:>9}");
    assert!(n > 0, "{shape}: nothing was counted at n");
    assert!(
        kn * 10 <= n * K * 11,
        "{shape}: {kn} steps at 4n against {n} at n, past 1.1 x {K}; at n {:?}, at 4n {:?}",
        small.stats,
        large.stats,
    );
}

/// A string object's text: its number, so each one reads back as itself.
fn string_of(num: u32) -> Object {
    text(&format!("object {num}"))
}

/// A literal string object holding `text`.
fn text(text: &str) -> Object {
    Object::String(PdfString {
        bytes: text.as_bytes().to_vec(),
        hex: false,
    })
}

/// A document of `bodies`, numbered from 1, under one classic table.
fn classic(bodies: &[String]) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (index, body) in bodies.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", index + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", bodies.len() + 1).as_bytes(),
    );
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            bodies.len() + 1
        )
        .as_bytes(),
    );
    out
}

/// The catalog and the page tree every shape opens with, then `rest`.
fn with_catalog(rest: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut bodies = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Count 0 /Kids [] >>".to_string(),
    ];
    bodies.extend(rest);
    bodies
}

/// n objects under one classic table, each read once.
fn objects(n: u32) -> Measured {
    let numbers: Vec<u32> = (3..3 + n).collect();
    let file = classic(&with_catalog(
        numbers.iter().map(|num| format!("(object {num})")),
    ));
    let read = measure(&file, &numbers, LadderLevel::Trust);
    for (&num, object) in numbers.iter().zip(&read.objects) {
        assert_eq!(**object, string_of(num));
    }
    read
}

#[test]
fn objects_under_a_classic_table_cost_work_linear_in_their_count() {
    holds_the_law("objects", &objects(500), &objects(2_000));
}

/// One array nested `depth` deep, holding a number.
fn nested(depth: u32) -> Measured {
    let body = format!(
        "{}7{}",
        "[ ".repeat(depth as usize),
        " ]".repeat(depth as usize)
    );
    let read = measure(&classic(&with_catalog([body])), &[3], LadderLevel::Trust);
    let mut at: &Object = &read.objects[0];
    for _ in 0..depth {
        let Object::Array(items) = at else {
            panic!("the nesting is cut short");
        };
        assert_eq!(items.len(), 1);
        at = &items[0];
    }
    assert_eq!(*at, Object::Int(7), "the innermost value is read");
    read
}

#[test]
fn an_array_nested_deeper_costs_work_linear_in_its_depth() {
    // Inside `MAX_NEST_DEPTH`, 256, at both sizes.
    holds_the_law("nesting", &nested(50), &nested(200));
}

/// A document updated `updates` times, each update a section of its own that
/// redefines object 3 and adds one object, chained to the last by `/Prev`.
fn sections(updates: u32) -> Measured {
    let mut file = classic(&with_catalog(["(object 3, revision 0)".to_string()]));
    let mut prev = last_startxref(&file);
    for revision in 1..=updates {
        let three = file.len();
        file.extend_from_slice(
            format!("3 0 obj\n(object 3, revision {revision})\nendobj\n").as_bytes(),
        );
        let added_num = 3 + revision;
        let added = file.len();
        file.extend_from_slice(
            format!("{added_num} 0 obj\n(object {added_num})\nendobj\n").as_bytes(),
        );
        let xref = file.len();
        file.extend_from_slice(
            format!(
                "xref\n3 1\n{three:010} 00000 n \n{added_num} 1\n{added:010} 00000 n \n\
                 trailer\n<< /Size {} /Root 1 0 R /Prev {prev} >>\nstartxref\n{xref}\n%%EOF\n",
                added_num + 1
            )
            .as_bytes(),
        );
        prev = xref;
    }
    let numbers: Vec<u32> = (3..=3 + updates).collect();
    let read = measure(&file, &numbers, LadderLevel::Trust);
    let doc = CosDocument::open(file.clone()).expect("opens");
    assert_eq!(
        doc.revisions().len(),
        updates as usize + 1,
        "every section of the chain is read"
    );
    assert_eq!(
        *read.objects[0],
        text(&format!("object 3, revision {updates}")),
        "the newest section's object 3 wins"
    );
    read
}

/// The offset the last `startxref` names.
fn last_startxref(file: &[u8]) -> usize {
    let text = String::from_utf8_lossy(file);
    let at = text.rfind("startxref\n").expect("a startxref") + "startxref\n".len();
    text[at..]
        .lines()
        .next()
        .and_then(|line| line.trim().parse().ok())
        .expect("its offset")
}

#[test]
fn a_longer_prev_chain_costs_work_linear_in_its_sections() {
    // Inside `MAX_XREF_CHAIN` at both sizes.
    holds_the_law("sections", &sections(50), &sections(200));
}

/// n cross-reference streams, each one's data holding every stream after it
/// and each leading to the next: sections that lie across each other, which no
/// file has whose saves were appended.
fn nested_sections(n: usize) -> Measured {
    // From the innermost out, each at its offset from the end of the last.
    let mut nest: Vec<u8> = vec![0; 3];
    let mut inner = 0usize;
    for depth in (0..n).rev() {
        let prev = match depth + 1 == n {
            true => String::new(),
            // Filled in once the front of the file is written.
            false => format!("/Prev {:010} ", 0),
        };
        let header = format!(
            "{} 0 obj\n<< /Type /XRef /W [1 1 1] /Size 900000 /Length {:010} {prev}>>\nstream\n",
            10 + depth,
            nest.len(),
        );
        inner = header.len();
        let mut whole = header.into_bytes();
        whole.extend_from_slice(&nest);
        whole.extend_from_slice(b"\nendstream\nendobj\n");
        nest = whole;
    }
    let mut file = b"%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
                     2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n"
        .to_vec();
    let start = file.len();
    file.extend_from_slice(&nest);
    for depth in 0..n.saturating_sub(1) {
        // Every header is as long as every other, but for the innermost's.
        let at = start + depth * inner;
        let placeholder = b"/Prev 0000000000";
        let from = file[at..]
            .windows(placeholder.len())
            .position(|window| window == placeholder)
            .expect("each leads to the next");
        let next = format!("/Prev {:010}", at + inner);
        file[at + from..at + from + next.len()].copy_from_slice(next.as_bytes());
    }
    file.extend_from_slice(format!("startxref\n{start}\n%%EOF\n").as_bytes());
    measure(&file, &[1, 2], LadderLevel::Rescan)
}

#[test]
fn sections_that_lie_across_each_other_cost_work_linear_in_the_file() {
    holds_the_law("nested", &nested_sections(75), &nested_sections(300));
}

/// A file of one object stream that has an object for each of `bodies`, which a
/// cross-reference stream names, each by its place there as `place` states it.
/// The file, the objects' numbers, and what the object stream holds.
fn packed(bodies: &[String], place: impl Fn(usize) -> u16) -> (Vec<u8>, Vec<u32>, String) {
    let n = bodies.len() as u32;
    let first_member = 4u32;
    let members: Vec<u32> = (first_member..first_member + n).collect();
    let mut prologue = String::new();
    let mut objects = String::new();
    for (num, body) in members.iter().zip(bodies) {
        prologue.push_str(&format!("{num} {} ", objects.len()));
        objects.push_str(body);
    }
    let data = format!("{prologue}{objects}");

    let mut file = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for body in [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Count 0 /Kids [] >>".to_string(),
    ] {
        offsets.push(file.len());
        file.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", offsets.len()).as_bytes());
    }
    offsets.push(file.len());
    file.extend_from_slice(
        format!(
            "3 0 obj\n<< /Type /ObjStm /N {n} /First {} /Length {} >>\nstream\n{data}\nendstream\nendobj\n",
            prologue.len(),
            data.len()
        )
        .as_bytes(),
    );

    // The cross-reference stream: free 0, the three objects in the file, the
    // members in the stream, and itself, at /W [1 4 2], uncompressed.
    let xref_num = first_member + n;
    let xref_at = file.len();
    let mut rows = Vec::new();
    let row = |rows: &mut Vec<u8>, kind: u8, field: u32, index: u16| {
        rows.push(kind);
        rows.extend_from_slice(&field.to_be_bytes());
        rows.extend_from_slice(&index.to_be_bytes());
    };
    row(&mut rows, 0, 0, 0xFFFF);
    for offset in &offsets {
        row(&mut rows, 1, *offset as u32, 0);
    }
    for (index, _) in members.iter().enumerate() {
        row(&mut rows, 2, 3, place(index));
    }
    row(&mut rows, 1, xref_at as u32, 0);
    file.extend_from_slice(
        format!(
            "{xref_num} 0 obj\n<< /Type /XRef /Size {} /W [1 4 2] /Root 1 0 R /Length {} >>\nstream\n",
            xref_num + 1,
            rows.len()
        )
        .as_bytes(),
    );
    file.extend_from_slice(&rows);
    file.extend_from_slice(
        format!("\nendstream\nendobj\nstartxref\n{xref_at}\n%%EOF\n").as_bytes(),
    );
    (file, members, data)
}

/// n objects in one object stream, which a cross-reference stream names.
fn object_stream(n: u32) -> Measured {
    let bodies: Vec<String> = (4..4 + n).map(|num| format!("(object {num}) ")).collect();
    let (file, members, _) = packed(&bodies, |index| index as u16);
    let read = measure(&file, &members, LadderLevel::Trust);
    for (&num, object) in members.iter().zip(&read.objects) {
        assert_eq!(**object, string_of(num));
    }
    read
}

#[test]
fn an_object_stream_of_more_objects_costs_work_linear_in_its_objects() {
    holds_the_law("object stream", &object_stream(500), &object_stream(2_000));
}

/// n objects in one object stream whose places there are all stated wrong: each
/// is found by its number, and is what it is.
fn misplaced(n: u32) -> Measured {
    let bodies: Vec<String> = (4..4 + n).map(|num| format!("(object {num}) ")).collect();
    let (file, members, _) = packed(&bodies, |index| (n as usize - index) as u16);
    let work = Work::new();
    let doc = CosDocument::open_counted(file, &work).expect("the shape opens");
    let opened = work.stats().bytes_scanned;
    for &num in &members {
        let object = doc.get_counted(ObjRef::new(num, 0), &work);
        assert_eq!(*object.expect("it reads"), string_of(num));
    }
    let found = doc
        .warnings()
        .into_iter()
        .filter(|warning| warning.kind == tinker_pdf_cos::WarningKind::ObjStmIndexMismatch);
    // The one in the middle may be where it says.
    assert!(found.count() + 1 >= n as usize);
    let stats = work.stats();
    assert_eq!(
        stats.bytes_scanned - opened,
        u64::from(n),
        "looked through once"
    );
    Measured {
        stats,
        objects: Vec::new(),
    }
}

/// **An object whose place in its container is wrong is looked for by its
/// number, and the numbers are looked through once** however many are wrong.
#[test]
fn an_object_stream_of_objects_in_other_places_costs_work_linear_in_them() {
    holds_the_law("misplaced", &misplaced(500), &misplaced(2_000));
}

/// Objects that are strings without an end, each read twice from `file`, where
/// they are what is left of `text` behind their parentheses: what they are, and
/// what the document holds of them, which is no more than `most`.
fn without_an_end(doc: &CosDocument, numbers: &[u32], text: &str, most: u64) -> Measured {
    let work = Work::new();
    let mut read = Vec::new();
    for _ in 0..2 {
        let mut from = 0;
        for &num in numbers {
            let own = format!("(object {num} ");
            from += text[from..].find(&own).expect("it is there") + own.len();
            let left = &text[from - own.len() + 1..];
            let object = doc.get_counted(ObjRef::new(num, 0), &work);
            let object = object.expect("an object reads");
            let is = object.as_string().map(|string| &string.bytes[..]);
            assert!(is == Some(left.as_bytes()), "{num} is what is left");
            read.push(Arc::downgrade(&object));
        }
    }
    let kept = read.iter().filter_map(Weak::upgrade);
    let mut kept: Vec<(*const Object, usize)> = kept
        .filter_map(|object| Some((Arc::as_ptr(&object), object.as_string()?.bytes.len())))
        .collect();
    kept.sort_unstable();
    kept.dedup();
    let held: u64 = kept.iter().map(|(_, length)| *length as u64).sum();
    assert!(held > 0 && held <= most, "{held} held of {most}");
    let stats = work.stats();
    assert!(stats.cache_bytes_held >= held && stats.cache_bytes_held <= most);
    Measured {
        stats,
        objects: Vec::new(),
    }
}

/// **What a document holds grows with its file and not with the square of it.**
/// A string that has no end is what is left of the file (7.3.4.2), and any number
/// of objects may each hold one: whoever reads them is handed each as it is, a
/// second time too, and the document keeps no more of them than eight times the
/// bytes there are to read, or than its budget where it has one. Together they
/// are three hundred times the file.
#[test]
fn strings_without_an_end_are_not_held_for_each_object_that_has_one() {
    let bodies = |n: u32, first: u32| -> Vec<String> {
        let one = |num: u32| format!("(object {num} and no end\n");
        (first..first + n).map(one).collect()
    };
    let in_the_file = |n: u32| {
        let file = classic(&with_catalog(bodies(n, 3)));
        let numbers: Vec<u32> = (3..3 + n).collect();
        let text = String::from_utf8(file.clone()).expect("it is text");
        (file, numbers, text)
    };
    let in_a_container = |n: u32| packed(&bodies(n, 4), |index| index as u16);
    let budget = 100_000;
    for (name, of) in [
        ("in the file", &in_the_file as &dyn Fn(u32) -> _),
        ("in a container", &in_a_container),
    ] {
        for how in ["a buffer", "a source", "a budget"] {
            let measured = [150, 600].map(|n| {
                let (file, numbers, text): (Vec<u8>, Vec<u32>, String) = of(n);
                let doc = match how {
                    "a source" => {
                        CosDocument::open_source(Arc::new(SliceSource::new(file.clone())))
                    }
                    _ => CosDocument::open(file.clone()),
                };
                let doc = doc.expect("it opens");
                let most = match how {
                    "a budget" => {
                        let accountant = Arc::new(Accountant::for_objects(budget));
                        assert!(doc.charge_objects_to(accountant));
                        budget
                    }
                    _ => 8 * (file.len() + text.len()) as u64,
                };
                let read = without_an_end(&doc, &numbers, &text, most);
                assert!(read.stats.work() < 4 * (file.len() + text.len()) as u64);
                read
            });
            // A window of a source is doubled for each until it has the rest of the file.
            if how != "a source" {
                holds_the_law(&format!("{name}, {how}"), &measured[0], &measured[1]);
            }
        }
    }
}

/// So it is of a document opened over another and what was appended to it
/// (P-17.4), in which such a string goes on into that: each of the two holds no
/// more than its own bytes have room for.
#[test]
fn a_reopened_document_holds_no_more_of_them() {
    let n = 600;
    let one = |num: u32| format!("(object {num} and no end\n");
    let mut bodies = with_catalog((3..3 + n).map(one));
    // The section is chained to by where the base's table is.
    bodies[1] = "<< /Type /Pages /Count 0 /Kids [] /Own true >>".to_string();
    let file = classic(&bodies);
    let text = String::from_utf8(file.clone()).expect("it is text");
    let table = text
        .rfind("startxref\n")
        .expect("it says where its table is");
    let table = text[table + 10..].lines().next().expect("a number");
    let size = n + 3;
    let at = file.len();
    let update = format!(
        "2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\nxref\n2 1\n{at:010} 00000 n \n\
         trailer\n<< /Size {size} /Root 1 0 R /Prev {table} >>\nstartxref\n{}\n%%EOF\n",
        at + "2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n".len()
    );
    let joined = format!("{text}{update}");
    let most = 8 * file.len() as u64;
    let base = Arc::new(CosDocument::open(file).expect("the base opens"));
    let reopened = CosDocument::reopen(&base, update.into_bytes()).expect("it reopens");
    assert_eq!(reopened.full_open, None, "only the update was read");
    let numbers: Vec<u32> = (3..3 + n).collect();
    let of_both = most + 8 * joined.len() as u64;
    without_an_end(&reopened.document, &numbers, &joined, of_both);
    without_an_end(&base, &numbers, &text, most);
}

/// n objects in a file whose `startxref` names nothing, so the open rescans
/// it and the repair scan finds every object.
fn repaired(n: u32) -> Measured {
    let numbers: Vec<u32> = (3..3 + n).collect();
    let mut file = b"%PDF-1.7\n".to_vec();
    let bodies = with_catalog(numbers.iter().map(|num| format!("(object {num})")));
    for (index, body) in bodies.iter().enumerate() {
        file.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", index + 1).as_bytes());
    }
    file.extend_from_slice(b"trailer\n<< /Root 1 0 R >>\nstartxref\n0\n%%EOF\n");
    let read = measure(&file, &numbers, LadderLevel::Rescan);
    for (&num, object) in numbers.iter().zip(&read.objects) {
        assert_eq!(**object, string_of(num));
    }
    assert!(
        read.stats.bytes_scanned > 0,
        "the repair scan searched the file"
    );
    read
}

#[test]
fn the_repair_scan_over_a_damaged_file_costs_work_linear_in_its_objects() {
    holds_the_law("repair scan", &repaired(500), &repaired(2_000));
}

/// The runs of bytes that n entries lead into, a byte of its own for each: what a look at one
/// entry's header has to go over before it knows what is there, or would by reading a token.
fn runs(n: usize) -> [(&'static str, Vec<u8>); 7] {
    let len = 10 * n;
    let of = |piece: &[u8]| piece.repeat(len / piece.len());
    let mut lines = b"% a line of it".to_vec();
    lines.resize(99, b' ');
    lines.push(b'\n');
    [
        ("white space", of(b" ")),
        ("lines of comments", of(&lines)),
        ("empty comments", of(b"%\n")),
        ("a comment", [&b"%"[..], &of(b" "), b"\n"].concat()),
        ("zeros", of(b"0")),
        ("digits", [&of(b"7")[..], b"\n"].concat()),
        ("strings that do not end", [&of(b"(")[..], b"\n"].concat()),
    ]
}

/// A document of `honest` objects that are where their entries lead, behind a catalog and a page
/// tree, and one more behind `run`, into which the entries of `lying` others lead. Its bytes, and
/// the numbers of the others.
fn led_astray(honest: u32, lying: u32, run: &[u8]) -> (Vec<u8>, Vec<u32>) {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    let bodies = with_catalog((0..honest).map(|_| "null".to_string()));
    for (index, body) in bodies.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", index + 1).as_bytes());
    }
    let begins = out.len();
    let next = offsets.len() + 1;
    out.extend_from_slice(run);
    out.extend_from_slice(format!("{next} 0 obj\n(it)\nendobj\n").as_bytes());
    offsets.push(begins);
    let step = run.len() / lying as usize;
    offsets.extend((0..lying as usize).map(|at| begins + at * step));
    let size = offsets.len() + 1;
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {size}\n0000000000 65535 f \n").as_bytes());
    for offset in &offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    let trailer = format!("trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n");
    out.extend_from_slice(trailer.as_bytes());
    let first = u32::try_from(next + 1).expect("a small number");
    (out, (first..first + lying).collect())
}

/// **What entries lead into is gone over once and not once for each of them.** Fifty thousand
/// entries of a file of one megabyte or of three lead into one run of white space, of comments,
/// of digits, or of strings that do not end, each to a byte of its own. The file opens in a dozen
/// steps for each of its bytes, whether they are most of its entries, for which it is scanned
/// for its objects, or fewer than those that are right, which are looked at one by one; and in
/// as many the objects are read that they are of, of which there is none.
///
/// By themselves the looks would go over half the run each, which is four thousand steps for
/// each byte of the file.
#[test]
fn entries_that_lead_into_one_run_cost_work_linear_in_the_file() {
    let n = 50_000u32;
    for at in 0..runs(100).len() {
        for ladder in [LadderLevel::Rescan, LadderLevel::Patch] {
            let measured = [n / K as u32, n].map(|n| {
                let honest = if ladder == LadderLevel::Patch {
                    n + 8
                } else {
                    1
                };
                let (name, run) = &runs(n as usize)[at];
                let (file, lying) = led_astray(honest, n, run);
                let read = measure(&file, &lying, ladder);
                for object in &read.objects {
                    assert_eq!(**object, Object::Null, "{name}: no such object");
                }
                // Some two hundred bytes for each entry, at the open and at the read of it, and
                // the file as often as a scan looks through it.
                let most = 12 * file.len() as u64;
                assert!(read.stats.work() < most, "{name}: {:?}", read.stats);
                (name.to_string(), read)
            });
            let [(name, small), (_, large)] = &measured;
            holds_the_law(&format!("{name}, {ladder:?}"), small, large);
        }
    }
}

/// `n` streams that have lost their `endstream`, each with what stands between
/// its generation and its `obj`, and with its data and what is behind those,
/// read from a buffer, from a source or once the file was scanned for its
/// objects, for its tables are nowhere.
fn lost_ends(n: u32, between: &str, (data, behind): (&str, &str), how: &str) -> Measured {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    let stream = format!("<< /Length 3 >> stream\n{data}{behind}");
    let mut bodies = with_catalog((0..n).map(|_| stream.clone()));
    for body in &mut bodies[..2] {
        body.push_str("\nendobj\n");
    }
    for (index, body) in bodies.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0{between}obj {body}", index + 1).as_bytes());
    }
    let (xref, size) = (out.len(), offsets.len() + 1);
    let entries = offsets.iter().map(|at| format!("{at:010} 00000 n \n"));
    let table = format!(
        "xref\n0 {size}\n0000000000 65535 f \n{}",
        entries.collect::<String>()
    );
    let trailer = format!("trailer\n<< /Size {size} /Root 1 0 R >>\n");
    let (table, at) = match how {
        "a repair" => (String::new(), 0),
        _ => (table, xref),
    };
    out.extend_from_slice(format!("{table}{trailer}startxref\n{at}\n%%EOF\n").as_bytes());

    let work = Work::new();
    let doc = match how {
        "a source" => CosDocument::open_source(Arc::new(SliceSource::new(out.clone()))),
        _ => CosDocument::open_counted(out.clone(), &work),
    };
    let doc = doc.expect("it opens");
    let ladder = match how {
        "a repair" => LadderLevel::Rescan,
        _ => LadderLevel::Trust,
    };
    assert_eq!(doc.ladder_level(), ladder, "{how}");
    for num in 3..3 + n {
        let r = ObjRef::new(num, 0);
        doc.get_counted(r, &work).expect("it reads");
        let found = doc.stream_decoded_counted(r, Some(&work));
        let found = found.expect("it decodes");
        // The last one goes on with the file where nothing ends it before that.
        let is_open = num == n + 2 && behind.is_empty();
        let is_it = match is_open {
            true => found.starts_with(data.as_bytes()),
            false => found == data.as_bytes(),
        };
        assert!(is_it, "{how}: {r}");
    }
    let stats = work.stats();
    assert!(stats.work() < 12 * out.len() as u64, "{how}: {stats:?}");
    Measured {
        stats,
        objects: Vec::new(),
    }
}

/// **An end that is not there is looked for once in a file and not once for each
/// stream.** By themselves a thousand looks for it would go through half the file
/// each, and so would the walks over the streams in as many files that streams
/// hold and that are cut short.
#[test]
fn streams_that_lost_their_end_cost_work_linear_in_the_file() {
    let plain = ("abcdefgh", "\nendobj\n");
    let neither = ("abcdefgh\n", "");
    let a_file = ("%PDF-1.7\n", "1 0 obj << >> stream\nab\n");
    for (name, between, stream, hows) in [
        (
            "lost ends",
            " ",
            plain,
            &["a buffer", "a source", "a repair"][..],
        ),
        ("no headers", "%\n", plain, &["a buffer", "a source"]),
        (
            "no ends at all",
            " ",
            neither,
            &["a buffer", "a source", "a repair"],
        ),
        ("files cut short", " ", a_file, &["a buffer", "a source"]),
    ] {
        for how in hows {
            let measured = [300, 1_200].map(|n| lost_ends(n, between, stream, how));
            holds_the_law(&format!("{name}, {how}"), &measured[0], &measured[1]);
        }
    }
}

/// `n` cross-reference streams (7.5.8), each naming one object and the one before
/// it, none of which has an `endstream`.
fn lost_sections(n: u32) -> Measured {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (index, body) in with_catalog((0..n).map(string_of_a)).iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", index + 1).as_bytes());
    }
    let size = 2 * n + 3;
    let mut previous = String::new();
    let mut at = 0;
    // The first names the catalog and the page tree beside its own.
    for section in 0..n {
        at = out.len();
        let (first, count) = match section {
            0 => (1, 3),
            _ => (section + 3, 1),
        };
        let own = n + 3 + section;
        out.extend_from_slice(
            format!(
                "{own} 0 obj << /Type /XRef /Size {size} /Root 1 0 R /W [1 4 1] {previous} \
                 /Index [{first} {count}] /Length {} >> stream\n",
                6 * count
            )
            .as_bytes(),
        );
        for num in first..first + count {
            out.push(1);
            let offset = u32::try_from(offsets[num as usize - 1]).expect("a small file");
            out.extend_from_slice(&offset.to_be_bytes());
            out.push(0);
        }
        out.extend_from_slice(b"\nendobj\n");
        previous = format!("/Prev {at}");
    }
    out.extend_from_slice(format!("startxref\n{at}\n%%EOF\n").as_bytes());
    let numbers: Vec<u32> = (3..3 + n).collect();
    let read = measure(&out, &numbers, LadderLevel::Trust);
    for (&num, object) in numbers.iter().zip(&read.objects) {
        assert_eq!(**object, string_of(num));
    }
    let most = 12 * out.len() as u64;
    assert!(read.stats.work() < most, "{:?}", read.stats);
    read
}

/// An object that says its number, `nth` of those behind the catalog and the
/// page tree.
fn string_of_a(nth: u32) -> String {
    format!("(object {})", nth + 3)
}

#[test]
fn sections_that_lost_their_end_cost_work_linear_in_the_file() {
    holds_the_law("sections", &lost_sections(300), &lost_sections(1_200));
}

/// `n` pages of one dictionary of `n` fonts, every other one in place, and of one
/// list of `n` annotations: as `how` says that they have it.
fn shared_by_pages(n: u32, how: &str) -> Measured {
    // The catalog, the page tree and what there is one of, then the pages, the fonts that are
    // objects and the annotations.
    let (pages, fonts) = (6..6 + n, 6 + n..6 + 2 * n);
    let annotations = 6 + 2 * n..6 + 3 * n;
    let by_name: String = fonts
        .clone()
        .map(|num| match num % 2 {
            0 => format!("/F{num} {num} 0 R "),
            _ => format!("/F{num} << /Subtype /Type1 /BaseFont /A >> "),
        })
        .collect();
    let kids: String = pages.clone().map(|num| format!("{num} 0 R ")).collect();
    let list: String = annotations
        .clone()
        .map(|num| format!("{num} 0 R "))
        .collect();
    let (inherited, own) = match how {
        "inherited" => ("/Resources << /Font 4 0 R /Pattern << /P 7 >> >>", ""),
        "by a reference" => ("", "/Resources 3 0 R"),
        _ => ("", "/Resources << /Font 4 0 R /Pattern << /P 7 >> >>"),
    };
    let mut bodies = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        format!("<< /Type /Pages /Count {n} /Kids [{kids}] /MediaBox [0 0 9 9] {inherited} >>"),
        "<< /Font 4 0 R /Pattern << /P 7 >> >>".to_string(),
        format!("<< {by_name} >>"),
        format!("[{list}]"),
    ];
    bodies.extend(
        pages
            .clone()
            .map(|_| format!("<< /Type /Page /Parent 2 0 R {own} /Annots 5 0 R >>")),
    );
    bodies.extend(fonts.map(|_| "<< /Subtype /Type1 /BaseFont /A >>".to_string()));
    bodies.extend(annotations.map(|_| "<< /Subtype /Text /Rect [0 0 1 1] >>".to_string()));
    let file = classic(&bodies);
    let doc = CosDocument::open(file.clone()).expect("it opens");
    let work = Work::new();
    let defects = validate_counted(&doc, &work);
    // Each page is told of what is none of its resources, and of nothing else; and the file of
    // the comment that it does not begin with.
    let told: Vec<_> = defects
        .iter()
        .map(|defect| (defect.object, defect.kind))
        .collect();
    let of_page = |num| (Some(ObjRef::new(num, 0)), DefectKind::ResourceUnresolved);
    let mut expected = vec![(None, DefectKind::BinaryCommentMissing)];
    expected.extend(pages.map(of_page));
    assert_eq!(told, expected, "{how}");
    let stats = work.stats();
    assert!(stats.work() < 12 * file.len() as u64, "{how}: {stats:?}");
    Measured {
        stats,
        objects: Vec::new(),
    }
}

/// **What pages share is held to the rules once and not once for each page**, by
/// the strict validator: by itself each of a thousand pages would go over a
/// thousand fonts and as many annotations.
#[test]
fn what_pages_share_costs_the_validator_work_linear_in_the_file() {
    for how in ["by a reference", "inherited", "each kind by a reference"] {
        let measured = [250, 1_000].map(|n| shared_by_pages(n, how));
        holds_the_law(&format!("shared, {how}"), &measured[0], &measured[1]);
    }
}

/// The counters are the parse's own: a document read twice through the
/// counted door costs nothing the second time, because the store answers, and
/// the open alone counts the sections it read.
#[test]
fn a_read_the_store_answers_parses_nothing() {
    let file = classic(&with_catalog(["(object 3)".to_string()]));
    let work = Work::new();
    let doc = CosDocument::open_counted(file, &work).expect("opens");
    let opened = work.stats();
    assert!(
        opened.tokens_lexed > 0,
        "the open lexed its table and trailer"
    );
    assert_eq!(opened.xref_entries_read, 4, "four rows in the table");
    let first = Work::new();
    doc.get_counted(ObjRef::new(3, 0), &first).expect("reads");
    assert_eq!(first.stats().objects_parsed, 1);
    let again = Work::new();
    doc.get_counted(ObjRef::new(3, 0), &again).expect("reads");
    assert_eq!(
        again.stats().work(),
        0,
        "the store answered the second read"
    );
}

/// `n` pages of one dictionary of `n` things that are no font, as the strict
/// validator goes over them.
fn broken_for_each(n: u32) -> Measured {
    let kids: String = (4..4 + n).map(|num| format!("{num} 0 R ")).collect();
    let fonts: String = (0..n).map(|nth| format!("/F{nth} 7 ")).collect();
    let mut bodies = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        format!("<< /Type /Pages /Count {n} /Kids [{kids}] /MediaBox [0 0 9 9] >>"),
        format!("<< /Font << {fonts} >> /ExtGState << /G << /ca 7 >> >> >>"),
    ];
    let page = "<< /Type /Page /Parent 2 0 R /Resources 3 0 R >>";
    bodies.extend((0..n).map(|_| page.to_string()));
    let file = classic(&bodies);
    let doc = CosDocument::open(file.clone()).expect("it opens");
    let work = Work::new();
    let defects = validate_counted(&doc, &work);
    // As many as a document's own warnings, with the first of each kind, and the one that says
    // that there were more.
    let kinds = tinker_pdf_cos::kind_counts(&defects);
    assert!(
        defects.len() <= MAX_WARNINGS + kinds.len(),
        "{n}: {}",
        defects.len()
    );
    assert_eq!(
        defects.last().map(|last| last.kind),
        Some(DefectKind::DefectCapReached)
    );
    let told = [
        "resource-unresolved",
        "ext-gstate-malformed",
        "defect-cap-reached",
    ];
    assert!(
        told.iter().all(|kind| kinds.contains_key(kind)),
        "{n}: {kinds:?}"
    );
    let stats = work.stats();
    assert!(stats.work() < 12 * file.len() as u64, "{n}: {stats:?}");
    Measured {
        stats,
        objects: Vec::new(),
    }
}

/// **What each of the pages would be told is not told without end**: by itself
/// each of four thousand pages is told of four thousand things that are no font.
#[test]
fn defects_that_pages_share_cost_the_validator_work_linear_in_the_file() {
    let measured = [1_000, 4_000].map(broken_for_each);
    holds_the_law("told for each page", &measured[0], &measured[1]);
}
