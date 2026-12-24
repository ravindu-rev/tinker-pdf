//! Linearized output (Annex F, phase 09).
//!
//! The point of a linearized file is that a reader holding only its first few
//! kilobytes can draw page one. That is a claim about *byte offsets*, so
//! every test here checks offsets against the bytes rather than checking that
//! the file merely opens — a file can open perfectly and still have its first
//! page scattered through the middle, which is the failure this feature
//! exists to prevent and the one a round-trip test cannot see.
//!
//! `qpdf --check` and `--show-linearization` are the external arbiters named
//! in the plan and are not run here; what is checked here is everything the
//! engine can verify about its own output without them.

mod written_support;

use std::sync::Arc;

use tinker_pdf_cos::{
    pages, AuthLevel, CosDocument, Dict, DocumentBuilder, DocumentEditor, Encryption, Name, ObjRef,
    Object, SliceSource, WriteMode, WriteOptions,
};

/// The password every encrypted fixture here opens with.
const PASSWORD: &str = "open-me";

fn document(page_count: usize) -> Arc<CosDocument> {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F0", b"Helvetica");
    builder.set_info(b"Title", "linearized");
    for index in 0..page_count {
        builder.add_page(200.0, 100.0, |page| {
            page.text(b"F0", 12.0, 10.0, 50.0, &format!("page {index}"));
        });
    }
    Arc::new(CosDocument::open(built("document", builder)).expect("it opens"))
}

fn linearized(page_count: usize) -> Vec<u8> {
    save(page_count, None)
}

/// Forty-eight deterministic bytes. Real callers pass real randomness; a test
/// wants the same document every run, and the key derivation cannot tell.
///
/// This is also what makes the reproducibility assertion meaningful: the
/// padding AES adds is a function of the plaintext's length, so the layout is
/// deterministic exactly when the entropy is.
fn entropy() -> [u8; 48] {
    let mut bytes = [0u8; 48];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = (index as u8).wrapping_mul(7).wrapping_add(11);
    }
    bytes
}

fn encrypted_linearized(page_count: usize) -> Vec<u8> {
    save(
        page_count,
        Some(Encryption {
            user_password: PASSWORD.to_string(),
            owner_password: "owner-me".to_string(),
            permissions: -1,
            entropy: entropy(),
        }),
    )
}

fn save(page_count: usize, encryption: Option<Encryption>) -> Vec<u8> {
    let editor = DocumentEditor::new(document(page_count));
    held_save(
        "save",
        &editor,
        &WriteOptions {
            mode: WriteMode::Rewrite,
            linearize: true,
            // Object streams pack objects into a container, which would put the
            // first page's objects inside the same blob as everything else and
            // defeat the layout entirely.
            object_streams: false,
            encryption,
            ..WriteOptions::default()
        },
    )
}

/// Reads one integer out of the linearization parameter dictionary.
fn parameter(bytes: &[u8], key: &str) -> u64 {
    let text = String::from_utf8_lossy(&bytes[..bytes.len().min(512)]).into_owned();
    let at = text
        .find(&format!("/{key} "))
        .unwrap_or_else(|| panic!("no /{key} in the parameter dictionary: {text}"));
    let rest = &text[at + key.len() + 2..];
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits
        .parse()
        .unwrap_or_else(|_| panic!("/{key} is not a number: {rest}"))
}

/// The first `/H` element: where the hint stream begins.
fn hint_offset(bytes: &[u8]) -> u64 {
    hint_element(bytes, 0)
}

/// The second `/H` element: how long the hint stream object is, in the file.
fn hint_length(bytes: &[u8]) -> u64 {
    hint_element(bytes, 1)
}

fn hint_element(bytes: &[u8], index: usize) -> u64 {
    let text = String::from_utf8_lossy(&bytes[..bytes.len().min(512)]).into_owned();
    let at = text.find("/H [ ").expect("an /H array");
    let rest = &text[at + 5..];
    let digits: String = rest
        .split_whitespace()
        .nth(index)
        .expect("both /H elements")
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().expect("a number")
}

/// The offset the file's last line points at, which is the first-page
/// cross-reference table (F.3.4).
fn final_startxref(bytes: &[u8]) -> usize {
    let tail_at = bytes.len().saturating_sub(64);
    let tail = String::from_utf8_lossy(&bytes[tail_at..]).into_owned();
    let at = tail.rfind("startxref\n").expect("a startxref");
    tail[at + 10..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .expect("a number")
}

/// Parses a classic cross-reference table straight out of the raw bytes.
///
/// Byte-level rather than through `from_utf8_lossy`, because a lossy decode
/// of a file with ciphertext in it changes the byte count and every offset
/// after that would be measured against the wrong string. It also means the
/// parse is a genuine claim about the table being in the clear: 7.6.1 exempts
/// both tables from encryption, and this function cannot succeed on a table
/// that is not.
///
/// Returns the in-use entries only, as (object number, offset).
fn classic_xref(bytes: &[u8], at: usize) -> Vec<(u32, u64)> {
    let (start, count, entries_at) = subsection_header(bytes, at);
    let entries = bytes.get(entries_at..).unwrap_or_default();
    let mut out = Vec::with_capacity(count);
    for index in 0..count {
        // 7.5.4: exactly twenty bytes, and the field positions are fixed.
        let entry = entries
            .get(index * 20..index * 20 + 20)
            .unwrap_or_else(|| panic!("entry {index} of {count} is missing"));
        assert_eq!(entry[10], b' ', "entry {index}: {entry:?}");
        assert_eq!(entry[16], b' ', "entry {index}: {entry:?}");
        assert_eq!(entry[18], b' ', "entry {index}: {entry:?}");
        assert!(
            matches!(entry[17], b'n' | b'f'),
            "entry {index} has no type: {entry:?}"
        );
        if entry[17] == b'f' {
            continue;
        }
        let offset: u64 = std::str::from_utf8(&entry[..10])
            .ok()
            .and_then(|t| t.parse().ok())
            .unwrap_or_else(|| panic!("entry {index} has no offset: {entry:?}"));
        out.push((start + index as u32, offset));
    }
    out
}

/// A classic cross-reference section's one subsection (7.5.4): the first
/// object number it covers, how many entries follow, and where they begin.
///
/// The first number is read rather than assumed. Annex F reserves no object
/// numbers, so a linearized file's front section starts wherever its head
/// group does, and a test that expected `0 N` there would be testing one
/// writer's habit rather than the format.
fn subsection_header(bytes: &[u8], at: usize) -> (u32, usize, usize) {
    let head = bytes.get(at..).unwrap_or_default();
    assert!(
        head.starts_with(b"xref\n"),
        "a cross-reference table begins at {at}"
    );
    let rest = &head[5..];
    let eol = rest
        .iter()
        .position(|b| *b == b'\n')
        .expect("a subsection header line");
    let header = std::str::from_utf8(&rest[..eol]).expect("the header is ASCII");
    let mut parts = header.split(' ');
    let start: u32 = parts
        .next()
        .and_then(|t| t.parse().ok())
        .expect("a first object number");
    let count: usize = parts
        .next()
        .and_then(|t| t.parse().ok())
        .expect("an entry count");
    (start, count, at + 5 + eol + 1)
}

/// How many of a section's entries are marked free (7.5.4: byte 17 is `f`).
fn free_entries(bytes: &[u8], at: usize) -> usize {
    let (_, count, entries_at) = subsection_header(bytes, at);
    (0..count)
        .filter(|index| bytes.get(entries_at + index * 20 + 17) == Some(&b'f'))
        .count()
}

/// Reads an `N G obj` header beginning exactly at `at` (7.3.10), returning the
/// object number and the offset just past the `obj` keyword.
///
/// Generic in the number on purpose. Annex F reserves none, so which object
/// leads the file and which one the primary hint stream is are both
/// consequences of the document's shape; a test that looked for `1 0 obj` or
/// `2 0 obj` would be pinning this writer's arithmetic instead of the layout.
fn object_header_at(bytes: &[u8], at: usize) -> Option<(u32, usize)> {
    let mut cursor = at;
    let number = read_number(bytes, &mut cursor)?;
    read_spaces(bytes, &mut cursor)?;
    read_number(bytes, &mut cursor)?;
    read_spaces(bytes, &mut cursor)?;
    if bytes.get(cursor..cursor.checked_add(3)?) != Some(&b"obj"[..]) {
        return None;
    }
    Some((number, cursor + 3))
}

fn read_number(bytes: &[u8], cursor: &mut usize) -> Option<u32> {
    let start = *cursor;
    while bytes.get(*cursor).is_some_and(u8::is_ascii_digit) {
        *cursor += 1;
    }
    if *cursor == start {
        return None;
    }
    std::str::from_utf8(bytes.get(start..*cursor)?)
        .ok()?
        .parse()
        .ok()
}

fn read_spaces(bytes: &[u8], cursor: &mut usize) -> Option<()> {
    let start = *cursor;
    while bytes.get(*cursor) == Some(&b' ') {
        *cursor += 1;
    }
    (*cursor > start).then_some(())
}

/// The first indirect object in the file, by position: (number, where its
/// header begins, where its body begins).
///
/// F.3.3 puts the linearization parameter dictionary there, whatever number
/// the layout gave it.
fn first_object(bytes: &[u8]) -> (u32, usize, usize) {
    for at in 0..bytes.len() {
        if at > 0 && !matches!(bytes[at - 1], b'\n' | b'\r') {
            continue;
        }
        if let Some((number, end)) = object_header_at(bytes, at) {
            return (number, at, end);
        }
    }
    panic!("no indirect object in the file");
}

/// The object number a trailer's `/Encrypt` entry names.
fn encrypt_reference(trailer: &str) -> u32 {
    let at = trailer.find("/Encrypt ").expect("an /Encrypt entry");
    trailer[at + 9..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .expect("an object number")
}

/// Where the main cross-reference table's `xref` keyword is.
///
/// `/T` no longer answers this: Table F.1 defines it as the offset of the
/// table's *first entry*, past the keyword and the subsection header. The
/// front trailer's `/Prev` is the offset of the table itself, and a reader
/// following the chain uses that.
fn main_xref_offset(bytes: &[u8]) -> usize {
    let trailer = trailer_after(bytes, final_startxref(bytes));
    let at = trailer
        .rfind("/Prev ")
        .expect("the front trailer chains onward");
    trailer[at + 6..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .expect("a number")
}

/// Every in-use entry from both cross-reference tables, merged.
fn object_offsets(bytes: &[u8]) -> std::collections::BTreeMap<u32, u64> {
    classic_xref(bytes, main_xref_offset(bytes))
        .into_iter()
        .chain(classic_xref(bytes, final_startxref(bytes)))
        .collect()
}

/// Every object number reachable from `start`, not counting the walk back up
/// the page tree through `/Parent`.
fn reachable(doc: &CosDocument, start: ObjRef) -> std::collections::BTreeSet<u32> {
    let mut live = std::collections::BTreeSet::new();
    let mut queue = vec![start.num];
    while let Some(num) = queue.pop() {
        if !live.insert(num) {
            continue;
        }
        let Ok(object) = doc.get(ObjRef::new(num, 0)) else {
            continue;
        };
        let mut found = Vec::new();
        collect_refs(object.as_ref(), &mut found, 0);
        for r in found {
            if !live.contains(&r) {
                queue.push(r);
            }
        }
    }
    live
}

fn collect_refs(object: &Object, out: &mut Vec<u32>, depth: u32) {
    if depth > 32 {
        return;
    }
    let dict = match object {
        Object::Ref(r) => {
            out.push(r.num);
            return;
        }
        Object::Array(items) => {
            for item in items {
                collect_refs(item, out, depth + 1);
            }
            return;
        }
        Object::Dict(dict) => dict,
        Object::Stream(stream) => &stream.dict,
        _ => return,
    };
    for (key, value) in dict.iter() {
        if *key == tinker_pdf_cos::Name::PARENT {
            continue;
        }
        collect_refs(value, out, depth + 1);
    }
}

/// The trailer dictionary that follows a table, as text.
fn trailer_after(bytes: &[u8], at: usize) -> String {
    let head = bytes.get(at..).unwrap_or_default();
    let found = find(head, b"trailer\n").expect("a trailer follows the table");
    let end = find(&head[found..], b">>\n").expect("the trailer ends") + found + 2;
    String::from_utf8_lossy(&head[found..end]).into_owned()
}

#[test]
fn a_linearized_file_still_opens_and_reads() {
    let bytes = linearized(4);
    let doc = CosDocument::open(bytes).expect("it opens");
    let collected = pages::collect(&doc);
    assert_eq!(collected.len(), 4, "every page is still there");

    let content = pages::content_bytes(&doc, &collected[0]);
    assert!(
        String::from_utf8_lossy(&content).contains("page 0"),
        "and page one still draws what it drew"
    );

    let metadata = tinker_pdf_cos::metadata(&doc);
    assert_eq!(metadata.title.as_deref(), Some("linearized"));
}

/// A page tree whose list of kids is an object of its own (7.3.10) is laid out
/// by its pages, as one that writes the list out is, and that object stands
/// with the tree's nodes.
#[test]
fn a_page_tree_whose_list_stands_apart_is_laid_out_by_its_pages() {
    let input = document(4);
    let catalog = input.catalog().expect("a catalog");
    let root = catalog.get_ref(Name::PAGES).expect("a page tree");
    let mut editor = DocumentEditor::new(Arc::clone(&input));
    let Some(Object::Dict(mut tree)) = editor.get(root) else {
        panic!("a node");
    };
    let list = editor.allocate();
    editor.put(list, tree.get(Name::KIDS).cloned().expect("a list"));
    tree.insert(Name::KIDS, Object::Ref(list));
    editor.put(root, Object::Dict(tree));
    let bytes = held_save(
        "a page tree whose list stands apart",
        &editor,
        &WriteOptions {
            mode: WriteMode::Rewrite,
            linearize: true,
            object_streams: false,
            ..WriteOptions::default()
        },
    );
    assert_eq!(parameter(&bytes, "N"), 4);
    let doc = CosDocument::open(bytes.clone()).expect("it opens");
    let read = pages::collect(&doc);
    assert_eq!(read.len(), 4);
    assert_eq!(
        parameter(&bytes, "O"),
        u64::from(read[0].reference.num),
        "the first page is page one"
    );
    let root = doc.catalog().and_then(|root| root.get_ref(Name::PAGES));
    let root = doc.get(root.expect("a page tree")).expect("a node");
    let list = root.as_dict().and_then(|root| root.get_ref(Name::KIDS));
    let at = object_offsets(&bytes);
    assert!(
        at[&list.expect("apart").num] < at[&read[0].reference.num],
        "before the first page, as the node is"
    );
}

// ---- The offset assertions -------------------------------------------------
//
// Each of these is the body of one test, factored out so the encrypted
// fixtures can be held to the *same* assertion rather than to a weaker new
// one written beside it. Encryption changes every length in the file and none
// of the claims, so an encrypted file that cannot pass these has a layout
// that describes bytes it does not contain.

/// F.3.3: the parameter dictionary is the first object in the file, before
/// anything else a reader would have to skip.
///
/// Found by *position*, not by number. F.3.1 numbers the head group after the
/// tail group, so the parameter dictionary's own number is whatever is left
/// when parts 7, 8 and 9 have been numbered from 1 — and it is object 1 only
/// in the degenerate case where there is no part 7, 8 or 9 at all.
fn assert_the_parameter_dictionary_comes_first(bytes: &[u8]) {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(200)]).into_owned();
    assert!(head.starts_with("%PDF-"), "the header: {head}");

    let (number, _, body) = first_object(bytes);
    let there = String::from_utf8_lossy(&bytes[body..bytes.len().min(body + 40)]).into_owned();
    assert!(
        there.trim_start().starts_with("<< /Linearized 1"),
        "object {number} leads the file and is not the parameter dictionary: {head}"
    );
}

/// `/L` is the file's own length. A reader uses it to tell a complete file
/// from a truncated one before parsing anything.
fn assert_the_declared_length_is_the_real_length(bytes: &[u8]) {
    assert_eq!(parameter(bytes, "L"), bytes.len() as u64);
}

/// `/H` points at the hint stream. Pointing anywhere else sends a reader
/// looking for a stream in the middle of another object.
fn assert_the_hint_stream_is_where_the_dictionary_says(bytes: &[u8]) {
    let at = hint_offset(bytes) as usize;

    let there = String::from_utf8_lossy(&bytes[at..bytes.len().min(at + 40)]).into_owned();
    let (number, body) = object_header_at(bytes, at)
        .unwrap_or_else(|| panic!("an indirect object begins at /H: {there}"));
    let after = String::from_utf8_lossy(&bytes[body..bytes.len().min(body + 40)]).into_owned();
    assert!(after.contains("stream"), "and it is a stream: {after}");

    // And the front cross-reference section places that same object at that
    // same byte. `/H` and the section are two statements about one object, and
    // a reader that reached the stream through the section rather than through
    // `/H` has to land on the same header — which is the half a check on `/H`
    // alone cannot make.
    let front = classic_xref(bytes, final_startxref(bytes));
    assert!(
        front.contains(&(number, at as u64)),
        "the first-page section puts object {number} at {at}: {front:?}"
    );

    // The second element is the object's length, so the two together frame
    // exactly one object. On an encrypted file this is the assertion that
    // `/H` was measured from the ciphertext: the hint stream is encrypted,
    // and a length taken from the plaintext lands short of `endobj`.
    let length = hint_length(bytes) as usize;
    let end = at + length;
    let tail =
        String::from_utf8_lossy(&bytes[end.saturating_sub(8)..bytes.len().min(end)]).into_owned();
    assert!(
        tail.ends_with("endobj\n"),
        "/H's length ends the hint stream object exactly, not at {tail:?}"
    );
}

/// `/T` points into the main cross-reference table, and `/E` at the end of
/// the first page's section — which must come before it.
///
/// Table F.1 makes `/T` the offset of the table's **first entry**, the free
/// entry for object zero, not of the `xref` keyword above it. Pointing it at
/// the keyword is what this did first; qpdf reads it as
/// `space before first xref item (/T) mismatch` and every other test in this
/// file passed anyway, because nothing else in the repository reads `/T` at
/// all.
fn assert_the_declared_offsets_are_ordered(bytes: &[u8]) {
    let end_of_first_page = parameter(bytes, "E");
    let xref_zero = parameter(bytes, "T");
    let table = main_xref_offset(bytes);
    let hint = hint_offset(bytes);

    assert!(hint < end_of_first_page, "the hint stream is inside part 5");
    assert!(
        end_of_first_page <= table as u64,
        "the first page ends before the main table begins: {end_of_first_page} vs {table}"
    );
    assert!(table < bytes.len());

    let there = String::from_utf8_lossy(&bytes[table..bytes.len().min(table + 8)]).into_owned();
    assert!(
        there.starts_with("xref"),
        "/Prev points at a table: {there}"
    );

    // 7.5.4: an entry is twenty bytes, `0000000000 65535 f \n` for a free one,
    // and object zero's is always free and always first.
    let entry = bytes
        .get(xref_zero as usize..xref_zero as usize + 20)
        .expect("/T points inside the file");
    assert_eq!(
        String::from_utf8_lossy(entry),
        "0000000000 65535 f \n",
        "/T names the first entry of the main table, not the keyword above it"
    );

    // And it is that table's first entry, not some other twenty bytes that
    // happen to read the same: the keyword and one subsection header line are
    // all that separate them.
    let header = String::from_utf8_lossy(&bytes[table + 5..xref_zero as usize]).into_owned();
    assert!(
        header.starts_with("0 ") && header.ends_with('\n'),
        "only a subsection header stands between them: {header:?}"
    );
}

/// F.3.4: the last line points back at the *first-page* table near the front.
/// That is the whole trick — a reader with the file's tail resolves page one
/// without ever seeing the middle.
fn assert_the_final_startxref_points_at_the_front(bytes: &[u8]) {
    let offset = final_startxref(bytes);

    assert!(
        (offset as u64) < parameter(bytes, "E"),
        "it points into the front of the file, not the back: {offset}"
    );

    let there = String::from_utf8_lossy(&bytes[offset..bytes.len().min(offset + 8)]).into_owned();
    assert!(
        there.starts_with("xref"),
        "and at a cross-reference table: {there}"
    );
}

/// Every entry in both tables points at the object it names.
///
/// This is the one that tells encrypt-then-measure from the reverse. The
/// declared offsets are all correct or all wrong together in the other
/// assertions; here each of a dozen entries is checked against the header it
/// claims to sit on, so an accumulating error shows up at the object where it
/// first exceeds one object's length and at every object after it.
fn assert_every_cross_reference_entry_points_at_its_object(bytes: &[u8]) {
    let mut checked = 0usize;
    for at in [final_startxref(bytes), main_xref_offset(bytes)] {
        for (number, offset) in classic_xref(bytes, at) {
            let want = format!("{number} 0 obj\n");
            let there = bytes
                .get(offset as usize..)
                .and_then(|s| s.get(..want.len()))
                .unwrap_or_default();
            assert_eq!(
                String::from_utf8_lossy(there),
                want,
                "the entry for object {number} points at {offset}, where object {number} is not"
            );
            checked += 1;
        }
    }
    assert!(
        checked >= 12,
        "only {checked} entries were checked, which is too few to catch a drift"
    );
}

/// The trailer's `/Size` covers every object the tables name (7.5.5 Table 15).
fn assert_the_trailer_size_covers_every_object(bytes: &[u8]) {
    let front_at = final_startxref(bytes);
    let trailer = trailer_after(bytes, front_at);
    let at = trailer.rfind("/Size ").expect("a /Size");
    let size: u32 = trailer[at + 6..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .expect("a number");

    let highest = classic_xref(bytes, front_at)
        .into_iter()
        .chain(classic_xref(bytes, main_xref_offset(bytes)))
        .map(|(number, _)| number)
        .max()
        .expect("some entries");
    assert!(
        size > highest,
        "/Size {size} must exceed the highest object number {highest}"
    );
}

#[test]
fn the_parameter_dictionary_comes_first() {
    assert_the_parameter_dictionary_comes_first(&linearized(3));
}

/// The headline claim: page one's objects are at the front. Without this the
/// file is an ordinary PDF wearing a `/Linearized` key, which is worse than
/// an ordinary PDF because a reader will trust it.
#[test]
fn the_first_pages_objects_precede_everything_else() {
    let bytes = linearized(6);
    let end_of_first_page = parameter(&bytes, "E");
    let first_page_object = parameter(&bytes, "O");

    let doc = CosDocument::open(bytes.clone()).expect("it opens");
    let collected = pages::collect(&doc);
    assert_eq!(collected.len(), 6);

    // The object `/O` names really is the first page.
    let first = collected[0].reference;
    assert_eq!(
        u64::from(first.num),
        first_page_object,
        "/O names the first page's object"
    );

    // Everything page one needs is inside the first `/E` bytes, and at least
    // one later page's content is not. The needle has to be the text that
    // distinguishes the pages: they share their opening operators, so a
    // prefix would match page one wherever it was really looking.
    let found = find(&bytes, b"(page 0)").expect("page one's content is in the file");
    assert!(
        (found as u64) < end_of_first_page,
        "page one's content is inside the first {end_of_first_page} bytes, at {found}"
    );

    let found = find(&bytes, b"(page 5)").expect("the last page's content is in the file");
    assert!(
        (found as u64) > end_of_first_page,
        "and the last page's content is after it, at {found}"
    );
}

/// 7.3.10: the array of the page tree's kids may be an object of its own. It is of the
/// document's part then, as the nodes are, so a reader that has the front of the file has
/// the tree; and its pages are the document's pages, one run each.
#[test]
fn a_page_tree_whose_kids_are_an_object_is_laid_out() {
    let mut editor = DocumentEditor::new(document(3));
    let catalog = editor.document().catalog().expect("a catalog");
    let root = catalog.get_ref(Name::PAGES).expect("a page tree");
    let tree = editor.document().get(root).expect("its root");
    let mut tree = tree.as_dict().expect("a node").clone();
    let array = editor.allocate();
    editor.put(array, tree.get(Name::KIDS).expect("its kids").clone());
    tree.insert(Name::KIDS, Object::Ref(array));
    editor.put(root, Object::Dict(tree));
    let bytes = held_save(
        "a page tree whose kids are an object",
        &editor,
        &WriteOptions {
            mode: WriteMode::Rewrite,
            linearize: true,
            object_streams: false,
            ..WriteOptions::default()
        },
    );

    let doc = CosDocument::open(bytes.clone()).expect("it opens");
    assert_eq!(parameter(&bytes, "N"), 3);
    assert_eq!(pages::collect(&doc).len(), 3);
    let root = doc.catalog().and_then(|c| c.get_ref(Name::PAGES));
    let tree = doc.get(root.expect("a page tree")).expect("its root");
    let array = tree.as_dict().and_then(|tree| tree.get_ref(Name::KIDS));
    let at = object_offsets(&bytes)[&array.expect("an object").num];
    assert!(at < parameter(&bytes, "E"), "the kids are at {at}");
}

/// F.3.1: the primary hint stream is part 5 and the first page's objects are
/// part 6, in that order.
///
/// It was the other way round, with `/E` reaching past the hint stream to
/// cover it. That reads as generous — everything page one needs, inside `/E`
/// — and it is the wrong claim twice over: Table F.1 defines `/E` as the end
/// of part 6, and a reader streaming the file wants the table that says what
/// to fetch *before* the thing it describes, not after it.
#[test]
fn the_hint_stream_comes_before_the_first_pages_objects() {
    let bytes = linearized(6);
    let hint = hint_offset(&bytes);
    let hint_end = hint + hint_length(&bytes);
    let end_of_first_page = parameter(&bytes, "E");

    let first_page_object = parameter(&bytes, "O") as u32;
    let at = *object_offsets(&bytes)
        .get(&first_page_object)
        .expect("/O is in a cross-reference table");

    assert!(
        hint_end <= at,
        "the hint stream ends at {hint_end}, before page one's first object at {at}"
    );
    assert!(
        at < end_of_first_page,
        "which is itself inside part 6, before /E at {end_of_first_page}"
    );

    // And `/E` stops at the end of part 6 rather than swallowing the hint
    // stream, which is only visible because the hint stream now sits ahead of
    // it: the two claims are independent.
    assert!(
        end_of_first_page > hint_end,
        "part 6 comes after part 5: /E {end_of_first_page} against {hint_end}"
    );

    // Exactly, not merely somewhere sensible. Part 7 begins with page two's
    // page object, so `/E` is that object's offset and nothing else — an `/E`
    // measured a little long still satisfies every inequality above, which is
    // how the old one survived reaching past the hint stream.
    let second_page = CosDocument::open(bytes.clone())
        .map(|doc| pages::collect(&doc)[1].reference.num)
        .expect("it opens");
    assert_eq!(
        end_of_first_page,
        *object_offsets(&bytes)
            .get(&second_page)
            .expect("page two is in a table"),
        "/E is where part 7 begins"
    );
}

/// The property F.4.1's per-page entries are read against.
///
/// A page-offset hint table gives a reader a *count*, not a list: it takes
/// that many consecutive object numbers starting at the page's own page
/// object. So the numbering is load-bearing, and nothing in this repository
/// depended on it before — the writer numbered by section in old-object
/// order, which put page one's font *ahead* of page one's page object and
/// sent qpdf looking for an object number the file does not contain.
#[test]
fn each_page_owns_a_consecutive_run_of_objects_led_by_its_page_object() {
    let bytes = linearized(6);
    let doc = CosDocument::open(bytes.clone()).expect("it opens");
    let collected = pages::collect(&doc);
    assert_eq!(collected.len(), 6);

    let numbers: Vec<u32> = collected.iter().map(|page| page.reference.num).collect();
    assert_eq!(
        u64::from(numbers[0]),
        parameter(&bytes, "O"),
        "/O leads the first run"
    );
    // Table F.4 item 1, verbatim: *the first object of the second page shall
    // have an object number of 1*. F.3.1 numbers parts 7, 8 and 9 sequentially
    // from there, so the later page objects ascend among themselves and page
    // one's sits above all of them, in the head group.
    assert_eq!(numbers[1], 1, "page two leads part 7: {numbers:?}");
    for pair in numbers[1..].windows(2) {
        assert!(
            pair[1] > pair[0],
            "the remaining pages ascend with page order: {numbers:?}"
        );
    }
    for num in &numbers[1..] {
        assert!(
            *num < numbers[0],
            "page one's object {} is above every other page's: {numbers:?}",
            numbers[0]
        );
    }

    // Page one's run is the *top* of the file's numbering: part 6 is the last
    // thing the head group holds, so nothing page one reaches is numbered
    // below `/O` and nothing at all is numbered above its run.
    //
    // This is a property of this writer's partition rather than of Annex F. A
    // conforming file may put a document-level object page one reaches below
    // `/O` — `lin1.pdf` in the fetched qpdf corpus numbers its outline
    // hierarchy above `/O` and its catalogue below — and the reader never
    // derives numbers, so it opens either.
    for num in reachable(&doc, collected[0].reference) {
        assert!(
            num >= numbers[0],
            "page one reaches object {num}, which is numbered below /O {}",
            numbers[0]
        );
    }

    // Every number between one page object and the next belongs to the page
    // above it. A run that swept in a neighbour's object would still be
    // consecutive; this is what says it is the *right* run.
    //
    // For a later page the claim is exclusive — anything a second page needed
    // would have gone to part 6 or part 8 (F.3.8) rather than travelling with
    // one page. Page one's run is deliberately not exclusive: that is where a
    // shared object the first page uses belongs, so a reader holding the front
    // of the file never has to reach past `/E`.
    let reach: Vec<std::collections::BTreeSet<u32>> = collected
        .iter()
        .map(|page| reachable(&doc, page.reference))
        .collect();
    // Where each run stops. Page one's is the last of the head group, so it
    // runs to the hint stream — F.3.6 numbers that last of all, above the
    // first page's objects, and the file says which object it is by putting
    // `/H` at its header. The last of the remaining pages runs to the bottom
    // of the head group, read off the front section's own subsection header
    // rather than assumed. (Parts 8 and 9 would sit in that gap; this fixture
    // has neither, and one that grew a part 8 would fail here rather than
    // quietly claim a shared object for its last page.)
    let head_first = subsection_header(&bytes, final_startxref(&bytes)).0;
    let hint = object_header_at(&bytes, hint_offset(&bytes) as usize)
        .expect("an object header at /H")
        .0;
    assert_eq!(
        hint,
        doc.max_object_number(),
        "the hint stream is the last object number in the file (F.3.6)"
    );
    let mut checked = 0usize;
    for (index, start) in numbers.iter().enumerate() {
        let end = match index {
            0 => hint,
            _ => numbers.get(index + 1).copied().unwrap_or(head_first),
        };
        assert!(
            end > *start + 1,
            "page {index} owns more than its page object"
        );
        for num in *start..end {
            assert!(
                reach[index].contains(&num),
                "object {num} sits in page {index}'s run without belonging to it"
            );
            if index > 0 {
                for (other, set) in reach.iter().enumerate() {
                    assert!(
                        other == index || !set.contains(&num),
                        "object {num} travels with page {index} and page {other} needs it too"
                    );
                }
            }
            checked += 1;
        }
    }
    assert!(checked >= 12, "only {checked} objects were checked");
}

/// 7.5.4 and F.3.1: the first-page cross-reference section is one subsection
/// over the head group, so it starts at the parameter dictionary's own object
/// number, covers every head object, and contains no free entry at all.
///
/// A free entry in the newer section overrides the main table reached through
/// `/Prev` (7.5.6). A section headed `0 N` therefore frees every number below
/// the head that it does not carry — which, with the head numbered first, is
/// every object the main table holds. That is the whole reason F.3.1 numbers
/// the tail group first, and this is the assertion that says so in bytes.
#[test]
fn the_first_page_section_is_the_head_group_and_frees_nothing() {
    for (case, bytes) in [
        ("plain", linearized(6)),
        ("encrypted", encrypted_linearized(6)),
    ] {
        let at = final_startxref(&bytes);
        let (first, count, _) = subsection_header(&bytes, at);

        let (parameters, _, _) = first_object(&bytes);
        assert_eq!(
            first, parameters,
            "the section starts at part 2's own number ({case})"
        );
        assert_eq!(
            free_entries(&bytes, at),
            0,
            "and frees nothing: header {first} {count} ({case})"
        );

        let doc = CosDocument::open(bytes.clone()).expect("it opens");
        assert_eq!(
            first as usize + count,
            doc.max_object_number() as usize + 1,
            "it reaches the top of the file's numbering ({case})"
        );

        let entries = classic_xref(&bytes, at);
        assert_eq!(entries.len(), count, "every entry is in use ({case})");
        for (index, (number, _)) in entries.iter().enumerate() {
            assert_eq!(
                *number,
                first + index as u32,
                "the head group is contiguous ({case}): {entries:?}"
            );
        }

        // And the main section is the other half of the numbering, with no
        // free entry of its own beyond object zero's — which is where 7.5.4's
        // head of the free list lives, and where Table F.1 item 6's `/T`
        // points.
        let main_at = main_xref_offset(&bytes);
        let (main_first, main_count, _) = subsection_header(&bytes, main_at);
        assert_eq!(main_first, 0, "the main section starts at zero ({case})");
        assert_eq!(
            free_entries(&bytes, main_at),
            1,
            "and frees only object zero ({case})"
        );
        assert_eq!(
            main_count, first as usize,
            "the two sections meet exactly ({case})"
        );
    }
}

#[test]
fn the_declared_length_is_the_real_length() {
    assert_the_declared_length_is_the_real_length(&linearized(3));
}

#[test]
fn the_hint_stream_is_where_the_dictionary_says() {
    assert_the_hint_stream_is_where_the_dictionary_says(&linearized(4));
}

#[test]
fn the_declared_offsets_are_ordered_the_way_the_layout_is() {
    assert_the_declared_offsets_are_ordered(&linearized(5));
}

#[test]
fn the_final_startxref_points_at_the_front_of_the_file() {
    assert_the_final_startxref_points_at_the_front(&linearized(8));
}

#[test]
fn every_cross_reference_entry_points_at_its_object() {
    assert_every_cross_reference_entry_points_at_its_object(&linearized(6));
}

#[test]
fn the_trailer_size_covers_every_object() {
    assert_the_trailer_size_covers_every_object(&linearized(6));
}

/// `/N` is the page count, which a reader shows before it has the pages.
#[test]
fn the_page_count_is_declared() {
    for count in [1usize, 2, 7] {
        let bytes = linearized(count);
        assert_eq!(parameter(&bytes, "N"), count as u64, "for {count} pages");
    }
}

/// Ruling 4: the same document written twice is the same bytes.
#[test]
fn linearized_output_is_deterministic() {
    assert_eq!(linearized(4), linearized(4));
}

/// A document with nothing to linearize around gets an ordinary file rather
/// than one claiming `/Linearized` and not being (ruling 2).
#[test]
fn a_document_with_no_pages_is_written_plainly() {
    let bytes = b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog >>\nendobj\n\
trailer\n<< /Size 2 /Root 1 0 R >>\n%%EOF\n";
    let doc = Arc::new(CosDocument::open(bytes.to_vec()).expect("it opens"));

    let editor = DocumentEditor::new(doc);
    let written = held_save(
        "a document with no pages is written plainly",
        &editor,
        &WriteOptions {
            mode: WriteMode::Rewrite,
            linearize: true,
            ..WriteOptions::default()
        },
    );

    assert!(
        !String::from_utf8_lossy(&written).contains("/Linearized"),
        "no claim is made that cannot be kept"
    );
    assert!(CosDocument::open(written).is_ok(), "and it still opens");
}

/// A document of `count` pages, each with `marks` annotations, whose tree lists the ones at `places`
/// and then all of them as many times as `more` says, under a node that it lists so often.
fn listed_again(count: usize, places: &[usize], more: usize, marks: usize) -> Arc<CosDocument> {
    let page = |at: usize| 4 + at * (2 + marks);
    let list = |numbers: &mut dyn Iterator<Item = usize>| -> String {
        numbers.map(|number| format!("{number} 0 R ")).collect()
    };
    let named = places.iter().map(|at| page(*at));
    let kids = list(&mut named.chain(vec![3; more]));
    let whole = places.len() + more * count;
    let under = list(&mut (0..count).map(page));
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        format!("<< /Type /Pages /Kids [{kids}] /Count {whole} /MediaBox [0 0 90 90] >>"),
        format!("<< /Type /Pages /Parent 2 0 R /Kids [{under}] /Count {count} >>"),
    ];
    for at in 0..count {
        let contents = page(at) + 1;
        let marked = list(&mut (contents + 1..=contents + marks));
        let content = format!("{at} 0 9 9 re f");
        objects.push(format!(
            "<< /Type /Page /Parent 3 0 R /Resources << >> /Contents {contents} 0 R \
             /Annots [{marked}] >>"
        ));
        objects.push(format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ));
        objects.extend(
            (0..marks)
                .map(|side| format!("<< /Type /Annot /Subtype /Square /Rect [0 0 9 {side}] >>")),
        );
    }

    let mut file = String::from("%PDF-1.7\n");
    let size = objects.len() + 1;
    let mut table = format!("xref\n0 {size}\n0000000000 65535 f \n");
    for (at, object) in objects.iter().enumerate() {
        table.push_str(&format!("{:010} 00000 n \n", file.len()));
        file.push_str(&format!("{} 0 obj\n{object}\nendobj\n", at + 1));
    }
    let start = file.len();
    file.push_str(&format!(
        "{table}trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n"
    ));
    let doc = CosDocument::open(file.into_bytes()).expect("it opens");
    assert_eq!(pages::collect(&doc).len(), whole);
    Arc::new(doc)
}

/// F.4.1: the hint tables say of a page what is true of the objects from its own on, so a page
/// that the tree has at several places is written as one at each: the file counts as many as a
/// reader finds, each looks as it did, and each has its own annotations. The document that is
/// saved keeps the one it has.
#[test]
fn a_page_at_several_places_is_laid_out_at_each() {
    let doc = listed_again(3, &[1, 0, 1, 2], 2, 2);
    let editor = DocumentEditor::new(Arc::clone(&doc));
    let options = WriteOptions {
        mode: WriteMode::Rewrite,
        linearize: true,
        object_streams: false,
        ..WriteOptions::default()
    };
    let bytes = held_save("a page at several places", &editor, &options);
    assert_eq!(parameter(&bytes, "N"), 10);
    assert!(!editor.is_dirty(), "the document is as it was");

    let written = CosDocument::open(bytes).expect("it opens");
    let read = |doc: &CosDocument| -> Vec<(Vec<u8>, usize)> {
        let annots = doc.intern(b"Annots");
        let of = |page: &pages::Page| {
            let dict = doc.get(page.reference).expect("a page");
            let dict = dict.as_dict().expect("a dictionary");
            let list = doc.resolve_key(dict, annots);
            let list = list.as_array().unwrap_or_default().len();
            (pages::content_bytes(doc, page), list)
        };
        pages::collect(doc).iter().map(of).collect()
    };
    assert_eq!(read(&written), read(&doc));
    let own = |list: fn(&CosDocument, &pages::Page) -> Vec<ObjRef>| {
        let pages = pages::collect(&written);
        let all: Vec<ObjRef> = pages.iter().flat_map(|page| list(&written, page)).collect();
        let apart: std::collections::BTreeSet<ObjRef> = all.iter().copied().collect();
        (all.len(), apart.len())
    };
    assert_eq!(own(|_, page| vec![page.reference]), (10, 10));
    let annotations = own(|doc, page| {
        let dict = doc.get(page.reference).expect("a page");
        let list = dict
            .as_dict()
            .map(|page| doc.resolve_key(page, doc.intern(b"Annots")));
        let list = list.expect("a dictionary");
        let list = list.as_array().unwrap_or_default();
        list.iter().filter_map(Object::as_objref).collect()
    });
    assert_eq!(
        annotations,
        (20, 20),
        "one annotation is on one page (12.5.2)"
    );
}

/// A few bytes list a page as often as they like, and what is on it with it. A document that
/// lists its pages again more often than a save copies them, or ones with more on them, is
/// written in the ordinary layout, as it is.
#[test]
fn a_page_listed_too_often_is_written_plainly() {
    for (what, more, links) in [("too often", 1_025, 0), ("with too much on it", 60, 2_000)] {
        let doc = listed_again(1, &[0], more, links);
        let editor = DocumentEditor::new(Arc::clone(&doc));
        let options = WriteOptions {
            mode: WriteMode::Rewrite,
            linearize: true,
            ..WriteOptions::default()
        };
        let bytes = held_save(what, &editor, &options);
        let ordinary = WriteOptions {
            linearize: false,
            ..options
        };
        assert!(bytes == held_save(what, &editor, &ordinary), "{what}");
        assert_eq!(
            pages::count(&CosDocument::open(bytes).expect("it opens")),
            1 + more as u32
        );
    }
}

/// Turning it off gives the ordinary layout, which is the default.
#[test]
fn linearization_is_off_by_default() {
    let editor = DocumentEditor::new(document(3));
    let plain = held_save(
        "linearization is off by default",
        &editor,
        &WriteOptions {
            mode: WriteMode::Rewrite,
            ..WriteOptions::default()
        },
    );
    assert!(!String::from_utf8_lossy(&plain).contains("/Linearized"));
}

// ---- Encryption and linearization together ---------------------------------

/// The headline.
///
/// Asking for both used to give an encrypted file with an ordinary layout:
/// `rewrite` guarded the linearized path with `encryption.is_none()`, so
/// encryption won silently and the layout request was discarded with no error
/// and no warning.
#[test]
fn an_encrypted_file_can_also_be_linearized() {
    let bytes = encrypted_linearized(6);
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(200)]).into_owned();
    assert!(
        head.contains("/Linearized 1"),
        "the layout request survived the encryption request: {head}"
    );

    let doc = CosDocument::open(bytes).expect("it opens");
    assert!(
        doc.is_encrypted(),
        "and the encryption request survived too"
    );
    assert_eq!(doc.auth_level(), AuthLevel::None, "it wants a password");
    assert_eq!(doc.authenticate(PASSWORD), Ok(AuthLevel::User));

    let collected = pages::collect(&doc);
    assert_eq!(collected.len(), 6, "every page is reachable");
    for (index, page) in collected.iter().enumerate() {
        let content = pages::content_bytes(&doc, page);
        assert!(
            String::from_utf8_lossy(&content).contains(&format!("page {index}")),
            "page {index} decrypts back to what it drew"
        );
    }

    assert_eq!(
        tinker_pdf_cos::metadata(&doc).title.as_deref(),
        Some("linearized"),
        "and so do the strings"
    );
}

/// The round trip above must not be passing through a plaintext file that
/// merely carries an `/Encrypt` dictionary. Each needle is proved present in
/// the unencrypted layout first, so an assertion cannot pass because the
/// needle was never there.
#[test]
fn a_linearized_encrypted_file_holds_no_plaintext_content() {
    let plain = linearized(6);
    let sealed = encrypted_linearized(6);

    for needle in [&b"(page 0)"[..], b"(page 5)", b"(linearized)"] {
        let shown = String::from_utf8_lossy(needle).into_owned();
        assert!(
            find(&plain, needle).is_some(),
            "{shown} is in the plaintext layout, so its absence below means something"
        );
        assert!(
            find(&sealed, needle).is_none(),
            "{shown} must be ciphertext in the encrypted layout"
        );
    }
}

// ---- The offsets, measured against the encrypted bytes ---------------------

/// The same assertions the unencrypted tests make, on an encrypted file.
///
/// Deliberately the *same* functions rather than weaker copies: the claims
/// linearization makes do not change when the file is encrypted, only the
/// lengths do, and a file that cannot meet them has a layout describing bytes
/// it does not contain. Six pages so a drift has room to accumulate.
#[test]
fn an_encrypted_file_makes_every_offset_claim_an_unencrypted_one_does() {
    let bytes = encrypted_linearized(6);

    assert_the_parameter_dictionary_comes_first(&bytes);
    assert_the_declared_length_is_the_real_length(&bytes);
    assert_the_hint_stream_is_where_the_dictionary_says(&bytes);
    assert_the_declared_offsets_are_ordered(&bytes);
    assert_the_final_startxref_points_at_the_front(&bytes);
    assert_every_cross_reference_entry_points_at_its_object(&bytes);
    assert_the_trailer_size_covers_every_object(&bytes);
}

/// The fixture's ciphertext really is longer than its plaintext, and by
/// enough, in enough places, for the wrong measuring order to show.
///
/// This is the trap the plan names. With a one-stream fixture, measuring
/// before encrypting moves only the objects after that stream, and with a
/// small enough file it can move them by an amount no assertion looks at. So
/// the numbers are asserted rather than assumed: every stream is at least
/// seventeen bytes longer encrypted — sixteen for the initialisation vector
/// and at least one for the padding, which is never empty because CBC pads a
/// whole block when the plaintext already fits — and the total across the
/// file is hundreds of bytes, which is more than one object's length.
#[test]
fn the_fixture_streams_encrypt_to_genuinely_different_lengths() {
    let bytes = encrypted_linearized(6);
    let doc = CosDocument::open(bytes).expect("it opens");
    assert_eq!(doc.authenticate(PASSWORD), Ok(AuthLevel::User));

    let mut streams = 0usize;
    let mut total_growth = 0u64;
    for (num, _) in doc.xref().iter() {
        let r = ObjRef::new(num, 0);
        let Ok(object) = doc.get(r) else { continue };
        let Object::Stream(stream) = object.as_ref() else {
            continue;
        };
        // /Length is what the file says, which is the encrypted length;
        // `stream_raw` hands back the plaintext now that we have the key.
        let declared = stream
            .dict
            .get_int(tinker_pdf_cos::Name::LENGTH)
            .expect("a /Length") as u64;
        let plain = doc.stream_raw(r).expect("it decrypts").len() as u64;
        assert!(
            declared >= plain + 17,
            "object {num}: /Length {declared} against {plain} plaintext bytes"
        );
        streams += 1;
        total_growth += declared - plain;
    }

    assert!(
        streams >= 7,
        "only {streams} streams, which is too few for a drift to accumulate"
    );
    assert!(
        total_growth > 150,
        "the ciphertext is only {total_growth} bytes longer in total"
    );
}

/// Ruling 4, in the form this gap needs: the same fixture written twice is
/// the same file, byte for byte.
///
/// Padding makes the layout depend on the plaintext's length, and the
/// initialisation vectors are derived from the file key — so if the entropy
/// were not deterministic neither would the offsets be. The entropy is
/// caller-supplied precisely so a caller who needs reproducibility can have
/// it, and this is the assertion that it is not accidental.
#[test]
fn an_encrypted_linearized_file_is_byte_for_byte_reproducible() {
    let first = encrypted_linearized(6);
    let second = encrypted_linearized(6);
    assert_eq!(
        first.len(),
        second.len(),
        "the same document twice is the same length"
    );
    assert!(first == second, "and the same bytes");
}

// ---- What stays in the clear (7.6.1) ---------------------------------------

/// The parameter dictionary is consulted *before* a reader authenticates, so
/// it has to be legible without the password. 7.6.1 does not exempt it; what
/// makes that sound is that it contains nothing encryption would touch, which
/// `linearize.rs` asserts for itself.
#[test]
fn the_parameter_dictionary_is_readable_without_the_password() {
    let bytes = encrypted_linearized(6);
    assert_the_parameter_dictionary_comes_first(&bytes);

    // Every field parses out of the raw bytes, with no key involved.
    for key in ["L", "O", "E", "N", "T"] {
        assert!(parameter(&bytes, key) > 0, "/{key} is legible and non-zero");
    }
    assert!(hint_offset(&bytes) > 0, "and so is /H");
}

/// Both tables stay clear because a reader finds them before it knows there
/// is an `/Encrypt` dictionary to look for. `classic_xref` cannot parse a
/// table that is not, so the parse is the assertion.
#[test]
fn both_cross_reference_tables_are_readable_without_the_password() {
    let bytes = encrypted_linearized(6);

    let front_at = final_startxref(&bytes);
    let front = classic_xref(&bytes, front_at);
    assert!(
        front.len() >= 4,
        "the first-page table carries its entries: {front:?}"
    );

    let main_at = main_xref_offset(&bytes);
    let main = classic_xref(&bytes, main_at);
    assert!(
        !main.is_empty(),
        "and so does the main table: {main:?} at {main_at}"
    );

    // Their trailers are clear with them; a table a reader cannot follow to
    // /Root and /Encrypt is no more use than an encrypted one.
    let front_trailer = trailer_after(&bytes, front_at);
    assert!(front_trailer.contains("/Root "), "{front_trailer}");
    assert!(
        front_trailer.contains("/Prev "),
        "and chains to the main table: {front_trailer}"
    );

    let main_trailer = trailer_after(&bytes, main_at);
    assert!(main_trailer.contains("/Root "), "{main_trailer}");
    let named = encrypt_reference(&front_trailer);
    assert_eq!(
        named,
        encrypt_reference(&main_trailer),
        "both trailers name the same encryption dictionary, for a reader that \
         started at either end: {front_trailer} / {main_trailer}"
    );

    // And the front section carries it. The `/Encrypt` dictionary is numbered
    // inside the head group for exactly this reason: a number outside it would
    // leave `/Encrypt N 0 R` resolvable only through `/Prev`, which is a tail
    // read before a streaming reader can decrypt anything at all.
    assert!(
        front.iter().any(|(number, _)| *number == named),
        "the first-page section places object {named}: {front:?}"
    );
}

/// The `/Encrypt` dictionary is the one object that can never be encrypted,
/// since a reader needs it before it can decrypt anything at all. It leads
/// part 4, so a reader holding the front of the file already has it.
#[test]
fn the_encryption_dictionary_is_readable_without_the_password() {
    let bytes = encrypted_linearized(6);

    // Which object it is comes from the trailer, not from a literal: the
    // number is whatever the head group's second slot turned out to be.
    let named = encrypt_reference(&trailer_after(&bytes, final_startxref(&bytes)));
    let needle = format!("\n{named} 0 obj\n");
    let at = find(&bytes, needle.as_bytes())
        .unwrap_or_else(|| panic!("object {named} is in the file"))
        + 1;
    let end = find(&bytes[at..], b"\nendobj\n").expect("and it ends") + at;
    let dict = String::from_utf8_lossy(&bytes[at..end]).into_owned();

    for needle in [
        "/Filter /Standard",
        "/V 5",
        "/R 6",
        "/CFM /AESV3",
        "/StmF /StdCF",
        "/StrF /StdCF",
        "/U <",
        "/O <",
        "/Perms <",
    ] {
        assert!(dict.contains(needle), "{needle} is in the clear: {dict}");
    }

    // And it is at the front, ahead of everything page one needs.
    assert!(
        (at as u64) < parameter(&bytes, "E"),
        "the /Encrypt dictionary is inside the first /E bytes, at {at}"
    );
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    (0..=haystack.len() - needle.len()).find(|&at| &haystack[at..at + needle.len()] == needle)
}

/// `compress` and `linearize` together.
///
/// `compress` had no effect at all on the linearized path: the ordinary
/// writer compresses inside `write_entry`, which this layout does not use, so
/// asking for both produced an uncompressed file and no error.
#[test]
fn compression_applies_to_a_linearized_file() {
    // Content long enough that deflate wins. A twenty-byte content stream
    // compresses to more than twenty bytes, and `maybe_compress` is right to
    // decline it, so a small fixture would prove nothing either way.
    let build = || {
        let mut builder = DocumentBuilder::new();
        builder.add_base_font(b"F0", b"Helvetica");
        for index in 0..6 {
            builder.add_page(400.0, 400.0, |page| {
                for line in 0..30 {
                    page.text(
                        b"F0",
                        10.0,
                        10.0,
                        f64::from(line) * 12.0,
                        &format!("page {index} line {line} of repeated filler text"),
                    );
                }
            });
        }
        Arc::new(
            CosDocument::open(built("compression applies to a linearized file", builder))
                .expect("it opens"),
        )
    };

    let save = |compress: bool| -> Vec<u8> {
        let editor = DocumentEditor::new(build());
        held_save(
            "compression applies to a linearized file",
            &editor,
            &WriteOptions {
                mode: WriteMode::Rewrite,
                linearize: true,
                object_streams: false,
                compress,
                ..WriteOptions::default()
            },
        )
    };

    let plain = save(false);
    let squeezed = save(true);

    assert!(
        squeezed.len() < plain.len(),
        "compression shrinks it: {} against {}",
        squeezed.len(),
        plain.len()
    );
    assert!(
        String::from_utf8_lossy(&squeezed).contains("/FlateDecode"),
        "and says so in the stream dictionaries"
    );

    // And it is still a linearized file that opens.
    let doc = CosDocument::open(squeezed.clone()).expect("it opens");
    assert_eq!(pages::collect(&doc).len(), 6);
    assert_eq!(
        parameter(&squeezed, "L"),
        squeezed.len() as u64,
        "with /L still describing the file it is in"
    );
}

/// **Page one read from the head inherits what its ancestors set** (7.7.3.4):
/// a page tree root carrying `/Rotate 90` and a `/CropBox` gives them to the
/// first page on the head-only open as on the full open, and the head-only
/// open reads them from the head, the page tree being in part 4, without
/// fetching the main table.
#[test]
fn the_first_page_read_from_the_head_inherits_its_rotation_and_crop_box() {
    let doc = document(3);
    let root = doc.trailer().get_ref(Name::ROOT).expect("a catalog");
    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    let pages_ref = editor
        .get(root)
        .and_then(|catalog| catalog.as_dict().and_then(|c| c.get_ref(Name::PAGES)))
        .expect("a page tree");
    let mut tree: Dict = editor
        .get(pages_ref)
        .and_then(|tree| tree.as_dict().cloned())
        .expect("a page tree dictionary");
    tree.insert(editor.intern(b"Rotate"), Object::Int(90));
    tree.insert(
        editor.intern(b"CropBox"),
        Object::Array([10, 10, 190, 90].into_iter().map(Object::Int).collect()),
    );
    editor.put(pages_ref, Object::Dict(tree));
    let bytes = held_save(
        "the first page read from the head inherits its rotation and crop box",
        &editor,
        &WriteOptions {
            mode: WriteMode::Rewrite,
            linearize: true,
            object_streams: false,
            ..WriteOptions::default()
        },
    );

    let full = CosDocument::open(bytes.clone()).expect("it opens");
    let head = CosDocument::open_source(Arc::new(SliceSource::new(bytes))).expect("it opens");
    assert!(
        head.first_page_end().is_some(),
        "the head-only path engages"
    );
    let walked = pages::at(&full, 0).expect("page one");
    let alone = pages::at(&head, 0).expect("page one from the head");
    assert_eq!(walked.rotation, 90, "the full open inherits the rotation");
    assert_eq!(
        alone.rotation, walked.rotation,
        "and the head-only open too"
    );
    assert_eq!(alone.crop_box, walked.crop_box, "and the crop box");
    assert_eq!(alone.media_box, walked.media_box);
    assert!(!head.main_table_fetched(), "page one is read from the head");
}

/// What `builder` writes, held to the validate-on-save helper as a document
/// this engine wrote from nothing it did not write.
#[track_caller]
fn built(label: &str, builder: tinker_pdf_cos::DocumentBuilder) -> Vec<u8> {
    let bytes = builder.finish();
    written_support::authored(label, &bytes);
    bytes
}

/// `editor` saved with `options`, held to the validate-on-save helper as a
/// rewrite of the bytes it was opened over: an encrypted save with the user
/// password it was sealed with.
#[track_caller]
fn held_save(
    label: &str,
    editor: &tinker_pdf_cos::DocumentEditor,
    options: &tinker_pdf_cos::WriteOptions,
) -> Vec<u8> {
    let bytes = editor.save(options);
    let input = editor.document().bytes();
    match &options.encryption {
        Some(encryption) => written_support::rewritten(
            label,
            input,
            written_support::Locked {
                bytes: bytes.clone(),
                key: written_support::Key::Password(&encryption.user_password),
            },
        ),
        None => written_support::rewritten(label, input, &bytes),
    };
    bytes
}
