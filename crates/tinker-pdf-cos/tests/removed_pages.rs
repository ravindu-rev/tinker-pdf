//! A page taken out of a document is in nothing that a save of it leads to,
//! whatever named it there, and in the editor it is still what it was.

mod removed_support;
mod written_support;

use std::collections::BTreeSet;
use std::sync::Arc;

use tinker_pdf_cos::{
    links, outline, pages, CosDocument, DestKind, Destination, Dict, DigestAlgorithm,
    DocumentEditor, Name, ObjRef, Object, OutlineEntry, OutlineItem, SignError, SignRefused,
    Signer, SigningRequest, SigningTarget, Target, WriteMode, WriteOptions,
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

/// A document of four pages, objects 3 to 6, each saying which it is, with
/// `catalog` in its catalog, `on` in each page and `more` objects from the
/// twelfth on.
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
        let says = format!("BT /F 12 Tf 20 20 Td (page {page}) Tj ET");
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

/// The documents whose pages are taken out, by what names them.
fn cases() -> Vec<(&'static str, Vec<u8>)> {
    let fixture = include_bytes!("../../../testdata/outline-3level.pdf");
    vec![
        ("the outline of a committed file", fixture.to_vec()),
        ("an outline", outlined()),
        ("named destinations", named()),
        ("links", linked()),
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
        assert!(says.expect("it decodes").ends_with(b"(page 4) Tj ET"));
    }
}

/// A signature nobody made, for its place in the file.
struct Unsigned;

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
