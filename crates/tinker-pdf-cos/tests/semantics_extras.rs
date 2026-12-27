//! Attachments, XMP and `/Limits` descent (phase 04).
//!
//! A tree exists so a lookup does not have to read all of it; attachments are
//! content a document plainly carries; XMP holds the identity and rights that
//! `/Info` does not. None of the three was reachable.

use tinker_pdf_cos::{
    attachments, form, limits, name_tree_lookup, outline, xmp_metadata, CosDocument, ObjRef,
    Resolver, WarningKind,
};

/// A document whose `/Dests` name tree has two levels and real `/Limits`, one
/// attachment, and an XMP stream.
fn document() -> CosDocument {
    let bytes: &[u8] = b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R /Metadata 20 0 R\n\
   /Names << /Dests 10 0 R /EmbeddedFiles 30 0 R >> >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>\nendobj\n\
10 0 obj\n<< /Kids [11 0 R 12 0 R] >>\nendobj\n\
11 0 obj\n<< /Limits [(alpha) (delta) ]\n\
   /Names [(alpha) [3 0 R /Fit] (delta) [3 0 R /Fit]] >>\nendobj\n\
12 0 obj\n<< /Limits [(mike) (zulu) ]\n\
   /Names [(mike) [3 0 R /Fit] (zulu) [3 0 R /Fit]] >>\nendobj\n\
20 0 obj\n<< /Type /Metadata /Subtype /XML /Length 44 >>\nstream\n\
<?xpacket?><rdf:RDF>identity here</rdf:RDF>\n\
endstream\nendobj\n\
30 0 obj\n<< /Names [(report.csv) 31 0 R] >>\nendobj\n\
31 0 obj\n<< /Type /Filespec /F (report.csv) /UF (report.csv)\n\
   /Desc (the numbers behind the report) /EF << /F 32 0 R >> >>\nendobj\n\
32 0 obj\n<< /Type /EmbeddedFile /Params << /Size 9 >> /Length 9 >>\nstream\n\
a,b,c\n1,2\n\
endstream\nendobj\n\
trailer\n<< /Size 33 /Root 1 0 R >>\n%%EOF\n";
    CosDocument::open(bytes).expect("it opens")
}

/// The lookup descends into the subtree whose limits admit the key, and only
/// that one.
#[test]
fn a_name_is_found_through_two_levels() {
    let doc = document();
    let root = ObjRef::new(10, 0);

    assert!(name_tree_lookup(&doc, root, b"alpha").is_some());
    assert!(name_tree_lookup(&doc, root, b"zulu").is_some());
    assert!(
        name_tree_lookup(&doc, root, b"nothing-here").is_none(),
        "a key in no subtree is not found"
    );
}

/// A key between the two subtrees belongs to neither, and the limits say so
/// without either being read.
#[test]
fn a_key_outside_every_limit_is_not_found() {
    let doc = document();
    assert!(name_tree_lookup(&doc, ObjRef::new(10, 0), b"golf").is_none());
}

/// A node with no `/Limits` is descended into anyway: the index being damaged
/// is no reason to conclude the entry is absent.
#[test]
fn a_node_without_limits_is_still_searched() {
    let bytes: &[u8] = b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n\
10 0 obj\n<< /Kids [11 0 R] >>\nendobj\n\
11 0 obj\n<< /Names [(only) (value)] >>\nendobj\n\
trailer\n<< /Size 12 /Root 1 0 R >>\n%%EOF\n";
    let doc = CosDocument::open(bytes).expect("it opens");
    assert!(name_tree_lookup(&doc, ObjRef::new(10, 0), b"only").is_some());
}

/// A tree that refers back to itself must not recurse forever.
#[test]
fn a_cyclic_tree_terminates() {
    let bytes: &[u8] = b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n\
10 0 obj\n<< /Kids [10 0 R] >>\nendobj\n\
trailer\n<< /Size 11 /Root 1 0 R >>\n%%EOF\n";
    let doc = CosDocument::open(bytes).expect("it opens");
    assert!(name_tree_lookup(&doc, ObjRef::new(10, 0), b"anything").is_none());
}

/// Attachments are content a document plainly carries — the spreadsheet next
/// to the report, the machine-readable half of an invoice — and a reader that
/// cannot list them hides it.
#[test]
fn attachments_are_listed_with_their_filenames() {
    let doc = document();
    let found = attachments(&doc);

    assert_eq!(found.len(), 1);
    assert_eq!(found[0].name, "report.csv");
    assert_eq!(found[0].filename, "report.csv");
    assert_eq!(
        found[0].description.as_deref(),
        Some("the numbers behind the report")
    );
    assert_eq!(found[0].size, Some(9));
}

/// The stream is handed over rather than read: listing what a document carries
/// should not cost what extracting it costs.
#[test]
fn an_attachment_hands_over_its_stream_to_read() {
    let doc = document();
    let found = attachments(&doc);
    let reference = found[0].stream.expect("the embedded stream");

    let bytes = doc.stream_decoded(reference).expect("it decodes");
    assert!(
        String::from_utf8_lossy(&bytes).contains("a,b,c"),
        "the caller can read the attachment itself"
    );
}

/// A table a document looks its names or its pages up in is read where its
/// root is written in place as it is where the root is an object of its own: no
/// entry of the catalog or of `/Names` that is a tree asks for a reference
/// (Tables 28 and 31).
#[test]
fn a_table_written_in_place_is_read() {
    let page = "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>\nendobj\n\
                4 0 obj\n<< /S /JavaScript /JS (go\\(\\)) >>\nendobj\n\
                5 0 obj\n<< /Type /Filespec /F (a.txt) >>\nendobj\n";
    let tables = [
        ("labels", "<< /Nums [0 << /S /r /St 4 >>] >>"),
        ("tree", "<< /Names [(in the tree) [3 0 R /Fit]] >>"),
        ("scripts", "<< /Names [(all) 4 0 R] >>"),
        ("files", "<< /Names [(a) 5 0 R] >>"),
        ("dictionary", "<< /in#20the#20dictionary [3 0 R /Fit] >>"),
    ];
    let written = |own: bool| {
        let mut objects = String::from(page);
        let mut at = |name: &str| {
            let table = tables.iter().zip(6..).find(|((of, _), _)| *of == name);
            let ((_, table), number) = table.expect("a table of the test's");
            if !own {
                return table.to_string();
            }
            objects.push_str(&format!("{number} 0 obj\n{table}\nendobj\n"));
            format!("{number} 0 R")
        };
        let catalog = format!(
            "<< /Type /Catalog /Pages 2 0 R /PageLabels {} /Dests {} \
             /Names << /Dests {} /JavaScript {} /EmbeddedFiles {} >> >>",
            at("labels"),
            at("dictionary"),
            at("tree"),
            at("scripts"),
            at("files")
        );
        let bytes = format!(
            "%PDF-1.7\n1 0 obj\n{catalog}\nendobj\n\
             2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n{objects}\
             trailer\n<< /Size 11 /Root 1 0 R >>\n%%EOF\n"
        );
        CosDocument::open(bytes.as_bytes()).expect("it opens")
    };
    for own in [true, false] {
        let doc = written(own);
        assert_eq!(outline::page_labels(&doc, 1), ["iv"], "own: {own}");
        let resolver = Resolver::new(&doc);
        for name in [&b"in the tree"[..], b"in the dictionary"] {
            assert!(resolver.resolve_named(name).is_some(), "own: {own}");
        }
        assert!(
            resolver.resolve_named(b"in neither").is_none(),
            "own: {own}"
        );
        let files: Vec<String> = attachments(&doc).into_iter().map(|a| a.name).collect();
        assert_eq!(files, ["a"], "own: {own}");
        let scripts = form::document_scripts(&doc);
        let scripts: Vec<&str> = scripts.iter().map(|script| script.name.as_str()).collect();
        assert_eq!(scripts, ["all"], "own: {own}");
    }
}

/// An outline is to be an object of its own (Table 28), and one that a producer
/// wrote in the catalog has its items all the same.
#[test]
fn an_outline_written_in_the_catalog_is_read() {
    let root = "<< /Type /Outlines /First 4 0 R /Last 4 0 R /Count 1 >>";
    for (outlines, own) in [("5 0 R", root), (root, "null")] {
        let bytes = format!(
            "%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R /Outlines {outlines} >>\nendobj\n\
             2 0 obj\n<< /Type /Pages /Count 1 /Kids [3 0 R] >>\nendobj\n\
             3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >>\nendobj\n\
             4 0 obj\n<< /Title (One) /Parent 5 0 R /Dest [3 0 R /Fit] >>\nendobj\n\
             5 0 obj\n{own}\nendobj\ntrailer\n<< /Size 6 /Root 1 0 R >>\n%%EOF\n"
        );
        let doc = CosDocument::open(bytes.as_bytes()).expect("it opens");
        let items = outline::outline(&doc);
        let titles: Vec<&str> = items.iter().map(|item| item.title.as_str()).collect();
        assert_eq!(titles, ["One"], "{outlines}");
        assert!(items.iter().all(|item| item.destination.is_some()));
    }
}

/// A document whose page labels are the tree of `nums`, with `more` from object
/// 4 on.
fn labelled(nums: &str, more: &[&str]) -> CosDocument {
    let mut bytes = format!(
        "%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R /PageLabels << /Nums [{nums}] >> >>\n\
         endobj\n2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n"
    );
    for (number, object) in (4..).zip(more) {
        bytes.push_str(&format!("{number} 0 obj\n{object}\nendobj\n"));
    }
    bytes.push_str("trailer\n<< /Size 9 /Root 1 0 R >>\n%%EOF\n");
    CosDocument::open(bytes.as_bytes()).expect("it opens")
}

/// A page has the label of the range it is in (12.4.2), whichever way that is
/// written and whatever it numbers from.
#[test]
fn a_page_is_labelled_by_the_range_it_is_in() {
    let of = |nums: &str, pages| {
        let doc = labelled(nums, &["/R", "5", "(p\\055)"]);
        outline::page_labels(&doc, pages)
    };
    // An entry of a dictionary may be an object of its own (7.3.10).
    let labels = of("0 << /S 4 0 R /St 5 0 R /P 6 0 R >>", 3);
    assert_eq!(labels, ["p-V", "p-VI", "p-VII"]);
    // The pages before the first range have none, of two ranges at one page the
    // last is it, and one past the last page labels none.
    let labels = of(
        "1 << /S /D >> 1 << /S /a >> 3 << /S /D /St 7 >> 9 << /S /R >>",
        5,
    );
    assert_eq!(labels, ["", "a", "b", "7", "8"]);
    assert_eq!(of("9 << /S /R >>", 2), ["", ""]);
    // One that begins before the first page has numbered pages there are none of.
    assert_eq!(of("-2 << /S /D >>", 2), ["3", "4"]);
    // The last number there is has no next.
    let last = i64::MAX.to_string();
    let from_it = format!("0 << /S /D /St {last} >>");
    assert_eq!(of(&from_it, 2), [&last[..], &last[..]]);
    let before = format!("{} << /S /D >>", i64::MIN);
    assert_eq!(of(&before, 1), [&last[..]]);
}

/// A tree with a range for each of many pages is gone through once, and not
/// once a page.
#[test]
fn as_many_ranges_as_pages_are_read() {
    let pages = 100_000;
    let nums: String = (0..pages)
        .map(|page| format!("{page} << /P (p{page}) >> "))
        .collect();
    let (labels, is_cut) = outline::page_labels_and_cut(&labelled(&nums, &[]), pages);
    assert!(!is_cut);
    assert_eq!(labels.len(), pages as usize);
    for (page, label) in labels.iter().enumerate() {
        assert_eq!(*label, format!("p{page}"));
    }
}

/// One range has a prefix of any length for any number of pages, and each page a
/// copy of it: the labels are read as far as [`limits::MAX_LABEL_BYTES`] go.
#[test]
fn labels_are_read_up_to_a_bound() {
    let prefix = "p".repeat(1 << 20);
    let doc = labelled(&format!("0 << /P ({prefix}) >>"), &[]);
    let (labels, is_cut) = outline::page_labels_and_cut(&doc, 100);
    assert!(is_cut);
    let read = labels.iter().take_while(|label| **label == prefix).count();
    assert_eq!(read, limits::MAX_LABEL_BYTES >> 20);
    assert_eq!(labels.len(), 100);
    assert!(labels.iter().skip(read).all(String::is_empty));
    let told = doc.warnings();
    assert!(told
        .iter()
        .any(|warning| warning.kind == WarningKind::PageLabelsTruncated));
}

#[test]
fn a_document_with_no_attachments_lists_none() {
    let bytes: &[u8] = b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n\
trailer\n<< /Size 3 /Root 1 0 R >>\n%%EOF\n";
    let doc = CosDocument::open(bytes).expect("it opens");
    assert!(attachments(&doc).is_empty());
    assert!(xmp_metadata(&doc).is_none());
}

/// XMP comes back unparsed. It is RDF/XML, and parsing it would mean an XML
/// reader this engine does not have and should not grow.
#[test]
fn xmp_metadata_is_reachable_as_bytes() {
    let doc = document();
    let xmp = xmp_metadata(&doc).expect("the metadata stream");
    assert!(String::from_utf8_lossy(&xmp).contains("identity here"));
}

/// The same absent-versus-empty rule `/Info` obeys, on the other metadata
/// path: a catalog naming a `/Metadata` stream that happens to be empty has
/// one, and `None` is reserved for a catalog that names none at all. An
/// archival profile requiring the stream to exist cares about the difference.
#[test]
fn an_empty_xmp_stream_is_present_rather_than_absent() {
    let bytes: &[u8] = b"%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R /Metadata 20 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Count 0 /Kids [] >>\nendobj\n\
20 0 obj\n<< /Type /Metadata /Subtype /XML /Length 0 >>\nstream\n\
endstream\nendobj\n\
trailer\n<< /Size 21 /Root 1 0 R >>\n%%EOF\n";
    let doc = CosDocument::open(bytes).expect("it opens");
    assert_eq!(xmp_metadata(&doc).as_deref(), Some(&[][..]));
}
