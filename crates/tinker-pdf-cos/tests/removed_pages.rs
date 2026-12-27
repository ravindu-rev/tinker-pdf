//! A page taken out of a document is in nothing that a save of it leads to,
//! whatever named it there, and in the editor it is still what it was.

mod removed_support;
mod written_support;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use tinker_pdf_cos::{
    links, outline, pages, trees, CosDocument, DestKind, Destination, Dict, DocumentEditor, Name,
    ObjRef, Object, OutlineEntry, OutlineItem, Target, WriteMode, WriteOptions,
};
#[cfg(feature = "signing")]
use tinker_pdf_cos::{
    DigestAlgorithm, SignError, SignRefused, Signer, SigningRequest, SigningTarget,
};

/// `objects` as a file of its own, numbered from one, the first the catalog.
fn file(objects: &[String]) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (index, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", index + 1).as_bytes());
    }
    let xref = out.len();
    let size = objects.len() + 1;
    out.extend_from_slice(format!("xref\n0 {size}\n0000000000 65535 f \n").as_bytes());
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!("trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
    );
    out
}

/// A document of four pages, objects 3 to 6, each saying which it is in the
/// first of two marked sequences, with `catalog` in its catalog, `on` in each
/// page and `more` objects from the twelfth on.
fn document(catalog: &str, on: [&str; 4], more: &[&str]) -> Vec<u8> {
    let mut objects = vec![
        format!("<< /Type /Catalog /Pages 2 0 R {catalog} >>"),
        "<< /Type /Pages /Count 4 /Kids [3 0 R 4 0 R 5 0 R 6 0 R] /MediaBox [0 0 200 100] \
         /Resources << /Font << /F 11 0 R >> >> >>"
            .to_owned(),
    ];
    for (page, on) in on.iter().enumerate() {
        let contents = page + 7;
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /Contents {contents} 0 R {on} >>"
        ));
    }
    for page in 1..=4 {
        let says = format!(
            "/P << /MCID 0 >> BDC BT /F 12 Tf 20 20 Td (page {page}) Tj ET EMC \
             /P << /MCID 1 >> BDC BT /F 12 Tf 20 60 Td (more) Tj ET EMC"
        );
        let length = says.len();
        objects.push(format!("<< /Length {length} >>\nstream\n{says}\nendstream"));
    }
    objects.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned());
    objects.extend(more.iter().map(|object| (*object).to_owned()));
    file(&objects)
}

/// A link that takes up a corner of its page.
fn link(does: &str) -> String {
    format!("<< /Type /Annot /Subtype /Link /Rect [9 9 20 20] /Border [0 0 0] {does} >>")
}

/// An outline whose items go to every page and to none, in every way an item
/// may go to one, on three levels.
fn outlined() -> Vec<u8> {
    document(
        "/Outlines 12 0 R /PageMode /UseOutlines \
         /Names << /Dests << /Names [(second) [4 0 R /Fit] (third) << /D [5 0 R /Fit] >>] >> >>",
        [""; 4],
        &[
            "<< /Type /Outlines /First 13 0 R /Last 16 0 R /Count 7 >>",
            "<< /Title (One) /Parent 12 0 R /Next 14 0 R /Dest [3 0 R /Fit] /First 17 0 R \
             /Last 17 0 R /Count 2 >>",
            "<< /Title (Two) /Parent 12 0 R /Prev 13 0 R /Next 15 0 R /Dest (second) >>",
            "<< /Title (A heading) /Parent 12 0 R /Prev 14 0 R /Next 16 0 R /First 19 0 R \
             /Last 19 0 R /Count 1 >>",
            "<< /Title (Elsewhere) /Parent 12 0 R /Prev 15 0 R \
             /A << /S /URI /URI (https://example.org/) /Next << /S /GoTo /D [6 0 R /Fit] >> >> >>",
            "<< /Title (Three) /Parent 13 0 R /A << /S /GoTo /D (third) >> /First 18 0 R \
             /Last 18 0 R /Count 1 >>",
            "<< /Title (Four) /Parent 17 0 R /Dest [6 0 R /XYZ 0 50 0] >>",
            "<< /Title (Four again) /Parent 15 0 R /A 20 0 R >>",
            "<< /S /GoTo /D [6 0 R /FitH 40] >>",
        ],
    )
}

/// Destinations by name, in a tree of two leaves, in the table the catalog had
/// before there were trees and in the tree of named pages (12.7.6), and links
/// that go by each.
fn named() -> Vec<u8> {
    let links = ["(first)", "(second)", "(third)", "/fourth", "/second-old"]
        .map(|name| link(&format!("/Dest {name}")))
        .join(" ");
    document(
        "/Dests << /fourth [6 0 R /Fit] /second-old << /D [4 0 R /Fit] >> >> \
         /Names << /Dests 12 0 R /Pages << /Names [(cover) 3 0 R (end) 6 0 R] >> >>",
        [
            &format!("/Annots [{links}]"),
            "",
            &format!("/Annots [{links} 15 0 R 16 0 R]"),
            "",
        ],
        &[
            "<< /Kids [13 0 R 14 0 R] >>",
            "<< /Limits [(first) (first)] /Names [(first) [3 0 R /Fit]] >>",
            "<< /Limits [(second) (third)] /Names [(second) [4 0 R /Fit] (third) 17 0 R] >>",
            &link("/A << /S /GoTo /D (second) >>"),
            &link("/A << /S /GoTo /D (third) /Next << /S /GoTo /D (first) >> >>"),
            "[5 0 R /FitR 0 0 50 50]",
        ],
    )
}

/// A link on each page to every page, written into the list of the page's
/// annotations or an object of its own, by the page, by its place and by an
/// action, and beside each a note that says nothing of a page.
fn linked() -> Vec<u8> {
    let direct = [3, 4, 5, 6]
        .map(|page| link(&format!("/Dest [{page} 0 R /Fit]")))
        .join(" ");
    let on = format!("/Annots [{direct} 12 0 R 13 0 R 14 0 R 15 0 R 16 0 R]");
    let note = "<< /Type /Annot /Subtype /Text /Rect [50 9 70 20] /Contents (a note) >>";
    document(
        "",
        [
            &on,
            &format!("/Annots [{direct} {note}]"),
            "/Annots 17 0 R",
            &format!("/Annots [{note}] /AA << /O << /S /GoTo /D [3 0 R /Fit] >> >>"),
        ],
        &[
            &link("/Dest [1 /Fit]"),
            &link("/A << /S /GoTo /D [5 0 R /Fit] >>"),
            &link("/A 18 0 R"),
            &link("/Dest [6 0 R /XYZ null null null]"),
            &link("/A << /S /URI /URI (https://example.org/) >>"),
            &format!("[{direct} {note}]"),
            "<< /S /Named /N /NextPage /Next [<< /S /GoTo /D [4 0 R /Fit] >> \
             << /S /GoTo /D [6 0 R /Fit] >>] >>",
        ],
    )
}

/// A tagged document: elements with what is in them on one page, on two and on
/// pages that only it or the element over it names, and trees that find them.
fn tagged() -> Vec<u8> {
    document(
        "/StructTreeRoot 12 0 R /MarkInfo << /Marked true >> /Lang (en)",
        [
            "/StructParents 0",
            "/StructParents 1",
            "/StructParents 2 /Annots [23 0 R]",
            "/StructParents 3",
        ],
        &[
            "<< /Type /StructTreeRoot /K 13 0 R /ParentTree 22 0 R /ParentTreeNextKey 5 \
             /IDTree << /Names [(four) 21 0 R (one) 15 0 R] >> >>",
            "<< /Type /StructElem /S /Document /P 12 0 R /K [14 0 R 17 0 R 20 0 R] >>",
            "<< /Type /StructElem /S /Sect /P 13 0 R /Pg 3 0 R /K [15 0 R 16 0 R] >>",
            "<< /Type /StructElem /S /H1 /P 14 0 R /Pg 3 0 R /ID (one) /K 0 >>",
            "<< /Type /StructElem /S /P /P 14 0 R /Pg 3 0 R \
             /K [1 << /Type /MCR /Pg 4 0 R /MCID 0 >>] >>",
            "<< /Type /StructElem /S /Sect /P 13 0 R /K [18 0 R 19 0 R] >>",
            "<< /Type /StructElem /S /P /P 17 0 R /Pg 4 0 R /K << /Type /MCR /MCID 1 >> >>",
            "<< /Type /StructElem /S /Link /P 17 0 R /Pg 5 0 R \
             /K [0 1 << /Type /OBJR /Obj 23 0 R >>] >>",
            "<< /Type /StructElem /S /Sect /P 13 0 R /K 21 0 R >>",
            "<< /Type /StructElem /S /P /P 20 0 R /Pg 6 0 R /ID (four) /K [0 1] >>",
            "<< /Nums [0 [15 0 R 16 0 R] 1 [16 0 R 18 0 R] 2 [19 0 R 19 0 R] \
             3 [21 0 R 21 0 R] 4 19 0 R] >>",
            &link("/StructParent 4 /Contents (the last page) /Dest [6 0 R /Fit]"),
        ],
    )
}

/// A document that opens with `does`.
fn opening(does: &str) -> Vec<u8> {
    document(&format!("/OpenAction {does}"), [""; 4], &[])
}

/// What a document opens with that goes to its second page, and then to its
/// fourth.
const CHAIN: &str = "<< /S /GoTo /D [4 0 R /Fit] /Next << /S /GoTo /D [6 0 R /FitH 40] >> >>";

/// A form with a field on two of the pages and one on another, an article over
/// three, parts of the document and what is done when something happens.
fn everything_else() -> Vec<u8> {
    let widget =
        |more: &str| format!("<< /Type /Annot /Subtype /Widget /Rect [30 9 50 20] /F 4 {more} >>");
    document(
        "/AcroForm << /Fields [12 0 R 15 0 R] /CO [12 0 R 15 0 R] >> /Threads [16 0 R] \
         /DPartRoot 20 0 R /AA << /WP << /S /Hide /T 14 0 R >> \
         /DP << /S /GoTo /D [5 0 R /Fit] >> >>",
        [
            "/Annots [13 0 R] /B [17 0 R] /DPart 22 0 R",
            "/B [18 0 R] /DPart 22 0 R /AA << /O << /S /Thread /D 0 >> >>",
            "/Annots [14 0 R 24 0 R] /DPart 23 0 R",
            "/Annots [15 0 R] /B [19 0 R] /DPart 23 0 R",
        ],
        &[
            "<< /FT /Tx /T (both) /Kids [13 0 R 14 0 R] >>",
            &widget("/Parent 12 0 R /P 3 0 R"),
            &widget("/Parent 12 0 R /P 5 0 R"),
            &widget("/FT /Tx /T (last) /P 6 0 R"),
            "<< /Type /Thread /F 17 0 R /I << /Title (an article) >> >>",
            "<< /Type /Bead /T 16 0 R /N 18 0 R /V 19 0 R /P 3 0 R /R [0 0 99 99] >>",
            "<< /Type /Bead /T 16 0 R /N 19 0 R /V 17 0 R /P 4 0 R /R [0 0 99 99] >>",
            "<< /Type /Bead /T 16 0 R /N 17 0 R /V 18 0 R /P 6 0 R /R [0 0 99 99] >>",
            "<< /Type /DPartRoot /DPartRootNode 21 0 R /NodeNameList [/All /Half] >>",
            "<< /Type /DPart /Parent 20 0 R /DParts [[22 0 R 23 0 R]] >>",
            "<< /Type /DPart /Parent 21 0 R /Start 3 0 R /End 4 0 R >>",
            "<< /Type /DPart /Parent 21 0 R /Start 5 0 R /End 6 0 R >>",
            &link("/A << /S /Thread /D 19 0 R >>"),
        ],
    )
}

/// The documents whose pages are taken out, by what names them.
fn cases() -> Vec<(&'static str, Vec<u8>)> {
    let fixture = include_bytes!("../../../testdata/outline-3level.pdf");
    vec![
        ("the outline of a committed file", fixture.to_vec()),
        ("an outline", outlined()),
        ("named destinations", named()),
        ("links", linked()),
        ("a structure", tagged()),
        ("where a document opens", opening("[5 0 R /XYZ 0 90 0]")),
        ("what a document opens with", opening(CHAIN)),
        ("a form, an article, parts and actions", everything_else()),
    ]
}

/// What takes pages out of a document of `count`, each way there is: every
/// page by itself, two one after the other, and every page but one or two.
fn ways(count: u32) -> Vec<(String, Vec<Option<u32>>, Vec<u32>)> {
    let every = 0..count;
    let mut ways = Vec::new();
    for page in every.clone() {
        let left = every.clone().filter(|other| *other != page).collect();
        ways.push((format!("page {page} deleted"), vec![Some(page)], left));
        ways.push((format!("page {page} kept"), vec![None], vec![page]));
    }
    let left = every.clone().skip(2).collect();
    ways.push(("the first two deleted".into(), vec![Some(0), Some(0)], left));
    ways.push((
        "the last and the first kept".into(),
        vec![None],
        vec![count - 1, 0],
    ));
    ways.push(("the second kept twice".into(), vec![None], vec![1, 1]));
    ways
}

fn opened(bytes: &[u8]) -> Arc<CosDocument> {
    Arc::new(CosDocument::open(bytes).expect("it opens"))
}

/// The ways a document is written, each with whether what nothing leads to is
/// left out.
fn modes() -> [(WriteOptions, bool); 4] {
    let with = |mode, garbage_collect, object_streams| WriteOptions {
        mode,
        garbage_collect,
        object_streams,
        ..WriteOptions::default()
    };
    [
        (with(WriteMode::Incremental, false, false), false),
        (with(WriteMode::Rewrite, false, false), false),
        (with(WriteMode::Rewrite, true, false), true),
        (with(WriteMode::Rewrite, true, true), true),
    ]
}

/// Holds every save of `editor`, over the document `input` is, to be sound and
/// to lead to none of the pages it has no longer.
#[track_caller]
fn hold(label: &str, input: &[u8], editor: &DocumentEditor) -> Vec<CosDocument> {
    let had = pages::collect(editor.document());
    let has: BTreeSet<ObjRef> = editor.page_refs().into_iter().collect();
    let gone = had.iter().map(|page| page.reference);
    let gone = gone.filter(|page| !has.contains(page));
    let gone: BTreeSet<u32> = gone.map(|page| page.num).collect();
    let saves = modes().map(|(options, collected)| {
        let label = format!("{label}, {:?}, collected: {collected}", options.mode);
        let bytes = editor.save(&options);
        let input = written_support::Handed::from(input).with_copies(editor.copies());
        let saved = written_support::rewritten(&label, input, &bytes);
        assert_eq!(pages::count(&saved), editor.page_count(), "{label}");
        removed_support::none_is_left(&label, &saved);
        let reached = removed_support::reached(&saved);
        assert!(gone.is_disjoint(&reached), "{label}: {gone:?}");
        // Nothing leads to them in the file, or they are not in it.
        let left_over = removed_support::left_over(&saved);
        match collected {
            true => assert_eq!(left_over, BTreeSet::new(), "{label}"),
            false => assert!(left_over.is_superset(&gone), "{label}: {left_over:?}"),
        }
        saved
    });
    saves.into()
}

/// No page that was taken out of a document, by itself or with others, is
/// reached from the trailer of what is saved of it, whatever named it.
#[test]
fn no_removed_page_is_reachable() {
    for (what, input) in cases() {
        let document = opened(&input);
        written_support::rewritten(what, &input, &input);
        for (how, steps, left) in ways(pages::count(&document)) {
            let label = format!("{what}, {how}");
            let mut editor = DocumentEditor::new(Arc::clone(&document));
            let had = editor.page_refs();
            for step in steps {
                match step {
                    Some(page) => assert!(editor.delete_page(page), "{label}"),
                    None => assert!(editor.keep_pages(&left), "{label}"),
                }
            }
            let has = editor.page_refs();
            assert_eq!(has.len(), left.len(), "{label}");
            assert_eq!(has[0], had[left[0] as usize], "{label}");
            hold(&label, &input, &editor);

            // What is appended is what an incremental save appends.
            let options = WriteOptions {
                mode: WriteMode::Incremental,
                ..WriteOptions::default()
            };
            let whole = editor.save(&options);
            let update = editor.save_update(&options);
            assert_eq!(whole, [&input[..], &update[..]].concat(), "{label}");
            let saved = opened(&whole);
            for number in editor.changed_numbers() {
                let at = ObjRef::new(number, 0);
                assert!(saved.get(at).is_ok(), "{label}: {at}");
            }
        }
    }
}

/// `items` as text: a title, the page it goes to counted from one, and in
/// brackets what is under it, with a `-` before one that is closed.
fn told(items: &[OutlineItem]) -> String {
    let item = |item: &OutlineItem| {
        let to = match &item.destination {
            Some(Destination::Explicit {
                page_index: Some(page),
                ..
            }) => format!(" {}", page + 1),
            Some(Destination::Named(name)) => format!(" by {}", String::from_utf8_lossy(name)),
            Some(Destination::Uri(uri)) => format!(" to {}", String::from_utf8_lossy(uri)),
            _ => String::new(),
        };
        let under = match item.children.is_empty() {
            true => String::new(),
            false => format!(" [{}]", told(&item.children)),
        };
        format!("{}{to}{under}", item.title)
    };
    let items: Vec<String> = items.iter().map(item).collect();
    items.join(", ")
}

/// What goes nowhere any more is left out of an outline and what is under it
/// takes its place, down to the last item, with which the outline goes.
#[test]
fn an_outline_closes_over_the_pages_that_are_gone() {
    let input = outlined();
    let document = opened(&input);
    let said = |edit: &dyn Fn(&mut DocumentEditor)| {
        let mut editor = DocumentEditor::new(Arc::clone(&document));
        edit(&mut editor);
        let mut saves = hold("an outline", &input, &editor).into_iter();
        let said = saves.next().map(|saved| told(&outline::outline(&saved)));
        let said = said.expect("a save");
        for saved in saves {
            assert_eq!(told(&outline::outline(&saved)), said);
        }
        said
    };
    assert_eq!(
        said(&|_| {}),
        "One 1 [Three by third [Four 4]], Two by second, A heading [Four again 4], \
         Elsewhere to https://example.org/"
    );
    assert_eq!(
        said(&|editor| assert!(editor.delete_page(0))),
        "Three by third [Four 3], Two by second, A heading [Four again 3], \
         Elsewhere to https://example.org/"
    );
    assert_eq!(
        said(&|editor| assert!(editor.delete_page(1))),
        "One 1 [Three by third [Four 3]], A heading [Four again 3], \
         Elsewhere to https://example.org/"
    );
    assert_eq!(
        said(&|editor| assert!(editor.keep_pages(&[1, 0]))),
        "One 2, Two by second, Elsewhere to https://example.org/"
    );

    // One that leads to nothing else, and is what the document opens with.
    let input = document_with_one_item();
    let document = opened(&input);
    let mut editor = DocumentEditor::new(document);
    assert!(editor.delete_page(3));
    for saved in hold("an outline of one item", &input, &editor) {
        let root = saved.trailer().get_ref(Name::ROOT);
        let catalog = saved.get(root.expect("a root")).expect("it reads");
        let catalog = catalog.as_dict().expect("a catalog");
        for key in [&b"Outlines"[..], b"PageMode"] {
            assert!(!catalog.contains_key(saved.intern(key)));
        }
    }
}

/// An outline of one item, which goes to the last page.
fn document_with_one_item() -> Vec<u8> {
    document(
        "/Outlines 12 0 R /PageMode /UseOutlines",
        [""; 4],
        &[
            "<< /Type /Outlines /First 13 0 R /Last 13 0 R /Count 1 >>",
            "<< /Title (The last) /Parent 12 0 R /Dest [6 0 R /Fit] >>",
        ],
    )
}

/// What is in an element of the structure of `doc`, by its kind: other elements,
/// the sequences of marked content as the page they are on, counted from one as
/// the pages say it, and their number there, and annotations. Each element's
/// place in the tree of parents is held to be what it has.
struct Elements<'d> {
    doc: &'d CosDocument,
    /// What the tree of parents has for each place.
    filed: BTreeMap<i64, Object>,
    /// The places that something in an element is filed at.
    met: BTreeSet<i64>,
}

impl Elements<'_> {
    /// The place in the tree of parents that `at`, a page or an annotation, has
    /// under `key`, and what is filed there.
    fn at(&mut self, at: ObjRef, key: &[u8]) -> &Object {
        let object = self.doc.get(at).expect("it reads");
        let dict = object.as_dict().expect("a dictionary");
        let place = dict.get_int(self.doc.intern(key)).expect("a place");
        self.met.insert(place);
        &self.filed[&place]
    }

    fn told(&mut self, element: ObjRef) -> String {
        let doc = self.doc;
        let itself = doc.get(element).expect("it reads");
        let itself = itself.as_dict().expect("an element");
        let key = |key: &[u8]| doc.intern(key);
        let page = itself.get_ref(key(b"Pg"));
        let kids = doc.resolve_key(itself, key(b"K"));
        let kids = match kids.as_array() {
            Some(kids) => kids.to_vec(),
            None => vec![itself.get(key(b"K")).cloned().expect("it has something")],
        };
        let mut told = Vec::new();
        for kid in kids {
            let (page, mcid) = match &*doc.resolve(&kid) {
                Object::Int(mcid) => (page, *mcid),
                Object::Dict(dict) if dict.contains_key(key(b"MCID")) => {
                    let mcid = dict.get_int(key(b"MCID")).expect("a number");
                    (dict.get_ref(key(b"Pg")).or(page), mcid)
                }
                Object::Dict(dict) if dict.contains_key(key(b"Obj")) => {
                    let object = dict.get_ref(key(b"Obj")).expect("an object");
                    assert_eq!(self.at(object, b"StructParent"), &Object::Ref(element));
                    told.push("a link".to_owned());
                    continue;
                }
                _ => {
                    told.push(self.told(kid.as_objref().expect("an element")));
                    continue;
                }
            };
            let page = page.expect("it is on a page");
            let filed = self.at(page, b"StructParents").as_array();
            let filed = filed.and_then(|filed| filed.get(usize::try_from(mcid).ok()?));
            assert_eq!(filed, Some(&Object::Ref(element)));
            told.push(format!("{}.{mcid}", page.num - 2));
        }
        let kind = itself.get_name(key(b"S")).expect("a kind");
        let kind = doc.name_bytes(kind).expect("a name");
        format!("{}[{}]", String::from_utf8_lossy(&kind), told.join(" "))
    }
}

/// The structure of `doc` as [`Elements`] tells it, held to be all that its tree
/// of parents and its tree of identifiers find.
fn structure(doc: &CosDocument) -> String {
    let root = doc.trailer().get_ref(Name::ROOT).expect("a root");
    let catalog = doc.get(root).expect("it reads");
    let catalog = catalog.as_dict().expect("a catalog");
    let root = catalog.get_ref(doc.intern(b"StructTreeRoot"));
    let root = doc.get(root.expect("a structure")).expect("it reads");
    let root = root.as_dict().expect("a dictionary");
    let parents = root.get(doc.intern(b"ParentTree")).expect("a tree");
    let mut elements = Elements {
        doc,
        filed: trees::number_tree_of(doc, parents).into_iter().collect(),
        met: BTreeSet::new(),
    };
    let top = root.get_ref(doc.intern(b"K")).expect("an element");
    let told = elements.told(top);
    let filed: BTreeSet<i64> = elements.filed.keys().copied().collect();
    assert_eq!(filed, elements.met, "{told}");
    told
}

/// An element goes with the last of what is on the pages that are left, and the
/// tree of parents finds what the elements have and nothing else.
#[test]
fn a_structure_has_what_is_on_the_pages_that_are_left() {
    let input = tagged();
    let document = opened(&input);
    for (kept, expected) in [
        (
            &[0, 1, 2, 3][..],
            "Document[Sect[H1[1.0] P[1.1 2.0]] Sect[P[2.1] Link[3.0 3.1 a link]] Sect[P[4.0 4.1]]]",
        ),
        (
            &[1, 2, 3],
            "Document[Sect[P[2.0]] Sect[P[2.1] Link[3.0 3.1 a link]] Sect[P[4.0 4.1]]]",
        ),
        (
            &[3, 2, 0],
            "Document[Sect[H1[1.0] P[1.1]] Sect[Link[3.0 3.1 a link]] Sect[P[4.0 4.1]]]",
        ),
        (
            &[0, 1, 3],
            "Document[Sect[H1[1.0] P[1.1 2.0]] Sect[P[2.1]] Sect[P[4.0 4.1]]]",
        ),
        // The link is on the third page, and goes to the last.
        (
            &[0, 1, 2],
            "Document[Sect[H1[1.0] P[1.1 2.0]] Sect[P[2.1] Link[3.0 3.1]]]",
        ),
        (&[3], "Document[Sect[P[4.0 4.1]]]"),
    ] {
        let mut editor = DocumentEditor::new(Arc::clone(&document));
        assert!(editor.keep_pages(kept));
        let label = format!("the pages {kept:?}");
        for saved in hold(&label, &input, &editor) {
            assert_eq!(structure(&saved), expected, "{label}");
        }
    }
}

/// Where a document opens goes with its page, and of what it does then what is
/// after that takes its place.
#[test]
fn what_a_document_opens_with_goes_with_its_page() {
    let there = "[4 0 R /Fit]";
    let first = "<< /S /GoTo /D [4 0 R /Fit] >>";
    let last = "<< /S /GoTo /D [6 0 R /FitH 40] >>";
    for (does, deleted, expected) in [
        (there, &[0, 0][..], None),
        (there, &[0, 1, 1], Some(there)),
        (there, &[1], None),
        (there, &[0], Some(there)),
        (there, &[3], Some(there)),
        (CHAIN, &[2], Some(CHAIN)),
        (CHAIN, &[1], Some(last)),
        (CHAIN, &[3], Some(first)),
        (CHAIN, &[3, 1], None),
    ] {
        let input = opening(does);
        let mut editor = DocumentEditor::new(opened(&input));
        for page in deleted {
            assert!(editor.delete_page(*page));
        }
        let label = format!("{does} without {deleted:?}");
        for saved in hold(&label, &input, &editor) {
            let root = saved.trailer().get_ref(Name::ROOT).expect("a root");
            let catalog = saved.get(root).expect("it reads");
            let catalog = catalog.as_dict().expect("a catalog");
            let does = catalog.get(saved.intern(b"OpenAction"));
            let does = does.map(|does| spelled(&saved, does));
            assert_eq!(does.as_deref(), expected, "{label}");
        }
    }
}

/// `value` of `doc` as a file has it, one of what these tests write.
fn spelled(doc: &CosDocument, value: &Object) -> String {
    let name = |name: Name| {
        let name = doc.name_bytes(name).expect("a name");
        format!("/{}", String::from_utf8_lossy(&name))
    };
    match value {
        Object::Name(value) => name(*value),
        Object::Array(items) => {
            let items: Vec<String> = items.iter().map(|item| spelled(doc, item)).collect();
            format!("[{}]", items.join(" "))
        }
        Object::Dict(dict) => {
            let entries = dict.iter();
            let entries =
                entries.map(|(key, item)| format!("{} {}", name(*key), spelled(doc, item)));
            format!("<< {} >>", entries.collect::<Vec<_>>().join(" "))
        }
        Object::Int(value) => value.to_string(),
        Object::Ref(at) => format!("{} 0 R", at.num),
        other => panic!("nobody wrote {other:?}"),
    }
}

/// The document's bytes with nothing after them but what changes nothing: how
/// an editor nothing was taken out of saves.
fn untouched(document: &Arc<CosDocument>, options: &WriteOptions) -> Vec<u8> {
    DocumentEditor::new(Arc::clone(document)).save(options)
}

/// A page that is back before the document is saved is the page it was, and
/// what led to it leads there: a save leaves out nothing of the editor's own,
/// so a second one writes the same, one after a rollback what there was, and
/// one after the page is put among the others again all that named it.
#[test]
fn a_page_that_is_put_back_is_as_it_was() {
    for (what, input) in cases() {
        let document = opened(&input);
        let mut editor = DocumentEditor::new(Arc::clone(&document));
        let before = editor.checkpoint();
        let page = editor.page_ref(1).expect("a second page");
        assert!(editor.delete_page(1));
        for (options, _) in modes() {
            let once = editor.save(&options);
            assert!(once == editor.save(&options), "{what}");
        }

        editor.restore(&before);
        for (options, _) in modes() {
            let saved = editor.save(&options);
            assert!(saved == untouched(&document, &options), "{what}");
        }
        let rolled_back = editor.transaction(|editor| {
            assert!(editor.keep_pages(&[0]));
            Err::<(), ()>(())
        });
        assert!(rolled_back.is_err());
        for (options, _) in modes() {
            let saved = editor.save(&options);
            assert!(saved == untouched(&document, &options), "{what}");
        }

        assert!(editor.delete_page(1));
        let last = editor.page_count();
        let past = format!("/Root/Pages/Kids/{last}");
        editor.set_entry(&past, Object::Ref(page)).expect("put");
        assert_eq!(editor.page_ref(last), Some(page));
        assert!(editor.move_page(last, 1));
        let root = document.trailer().get_ref(Name::ROOT).expect("a root");
        for saved in hold(what, &input, &editor) {
            let root = Object::Ref(root);
            assert_eq!(document.difference(&root, &saved, &root), None, "{what}");
        }
    }
}

/// A page that came in with an edit goes as one of the file does.
#[test]
fn a_page_of_the_editors_own_goes_too() {
    let input = document("", [""; 4], &[]);
    let mut editor = DocumentEditor::new(opened(&input));
    let new = editor.insert_page(2, 50.0, 50.0).expect("a page");
    let to = |index| Target::Page {
        index,
        view: DestKind::Fit,
    };
    let entry = |title: &str, index| OutlineEntry {
        title: title.to_owned(),
        target: Some(to(index)),
        open: false,
        children: Vec::new(),
        ..OutlineEntry::default()
    };
    assert!(editor.set_outline(&[entry("new", 2), entry("last", 4)]));
    assert!(editor.add_named_destination(b"new", 2, DestKind::Fit));
    let mut dict = Dict::new();
    let link = Object::Name(editor.intern(b"Link"));
    dict.insert(editor.intern(b"Subtype"), link);
    let sides = [0, 0, 9, 9].map(Object::Int).to_vec();
    dict.insert(editor.intern(b"Rect"), Object::Array(sides));
    dict.insert(
        editor.intern(b"Dest"),
        Object::Array(vec![Object::Ref(new), Object::Name(editor.intern(b"Fit"))]),
    );
    assert!(editor.add_annotation(0, dict).is_some());
    assert!(editor.delete_page(2));

    for saved in hold("a page inserted and deleted", &input, &editor) {
        assert!(!removed_support::reached(&saved).contains(&new.num));
        assert_eq!(told(&outline::outline(&saved)), "last 4");
        let first = pages::collect(&saved)[0].reference;
        assert_eq!(links(&saved, first), []);
    }
}

/// A page made a template since is out of the page tree on purpose (12.7.6):
/// the document keeps it where it is named.
#[test]
fn a_page_made_a_template_stays() {
    let input = named();
    let mut editor = DocumentEditor::new(opened(&input));
    let page = editor.page_ref(3).expect("the last page");
    assert!(editor.delete_page(3));
    let Some(Object::Dict(mut dict)) = editor.get(page) else {
        panic!("a page is a dictionary");
    };
    let template = Object::Name(editor.intern(b"Template"));
    dict.insert(editor.intern(b"Type"), template);
    editor.put(page, Object::Dict(dict));
    editor
        .remove_entry(&format!("{page}/Parent"))
        .expect("it had a parent");
    let named = Object::Array(vec![
        Object::String(tinker_pdf_cos::PdfString::literal(b"end".to_vec())),
        Object::Ref(page),
    ]);
    let mut tree = Dict::new();
    tree.insert(editor.intern(b"Names"), named);
    editor
        .set_entry("/Root/Names/Templates", Object::Dict(tree))
        .expect("it is named");
    for (options, _) in modes() {
        let bytes = editor.save(&options);
        let saved = written_support::rewritten("a template", &input, &bytes);
        assert_eq!(pages::count(&saved), 3);
        removed_support::none_is_left("a template", &saved);
        let kept = saved.get(page).expect("it reads");
        let contents = kept
            .as_dict()
            .and_then(|page| page.get_ref(saved.intern(b"Contents")));
        let says = saved.stream_decoded(contents.expect("its content"));
        let says = String::from_utf8(says.expect("it decodes")).expect("it is ASCII");
        assert!(says.contains("(page 4) Tj"), "{says}");
    }
}

/// A signature nobody made, for its place in the file.
#[cfg(feature = "signing")]
struct Unsigned;

#[cfg(feature = "signing")]
impl Signer for Unsigned {
    fn digest_algorithm(&self) -> DigestAlgorithm {
        DigestAlgorithm::Sha256
    }

    fn sign(&self, _digest: &[u8]) -> Result<Vec<u8>, SignRefused> {
        Ok(vec![0x30; 64])
    }
}

/// A signed save leads to none of the pages either, and a field that went with
/// its page is none to sign.
#[cfg(feature = "signing")]
#[test]
fn a_signed_save_leads_to_none() {
    let field = |name: &str, page: u32| {
        format!(
            "<< /Type /Annot /Subtype /Widget /FT /Sig /T ({name}) /Rect [0 0 0 0] /F 132 \
             /P {page} 0 R >>"
        )
    };
    let input = document(
        "/AcroForm << /Fields [12 0 R 13 0 R] /SigFlags 1 >> \
         /Names << /Dests << /Names [(last) [6 0 R /Fit]] >> >>",
        ["/Annots [12 0 R]", "", "", "/Annots [13 0 R]"],
        &[&field("first", 3), &field("last", 6)],
    );
    let options = WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    };
    let signer = Unsigned;
    let sign = |editor: &mut DocumentEditor, target| {
        editor.save_signed(&options, &SigningRequest::new(target, &signer))
    };
    let mut editor = DocumentEditor::new(opened(&input));
    assert!(editor.delete_page(3));
    let last = SigningTarget::Field("last".to_owned());
    assert!(matches!(
        sign(&mut editor, last),
        Err(SignError::NoSuchField(name)) if name == "last"
    ));
    for target in [
        SigningTarget::Field("first".to_owned()),
        SigningTarget::NewInvisibleField {
            name: "new".to_owned(),
        },
    ] {
        let mut editor = DocumentEditor::new(opened(&input));
        assert!(editor.delete_page(3));
        let bytes = sign(&mut editor, target).expect("it is signed");
        let saved = written_support::rewritten("a signed save", &input, &bytes);
        assert_eq!(pages::count(&saved), 3);
        removed_support::none_is_left("a signed save", &saved);
        let names: Vec<String> = tinker_pdf_cos::fields(&saved)
            .into_iter()
            .map(|field| field.name)
            .collect();
        assert!(!names.contains(&"last".to_owned()), "{names:?}");
        assert!(names.contains(&"first".to_owned()), "{names:?}");
    }
}
