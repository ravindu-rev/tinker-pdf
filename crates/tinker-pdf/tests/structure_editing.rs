//! The structure tree of a document edited (14.7): each edit is read back from the saved
//! document through the structure view, with the parent tree, the identifiers and the content
//! beside it, and what may not be is refused with nothing changed.

#![cfg_attr(
    not(feature = "full"),
    allow(
        dead_code,
        unused_imports,
        unused_variables,
        reason = "a build that leaves some of the parts out runs the tests of the others"
    )
)]

mod render_support;
mod written_support;

use std::collections::BTreeMap;

use render_support::{raw_pdf, raw_stream};
use tinker_pdf::structure::StructureFaultKind;
use tinker_pdf::structure_edit::{
    add, move_to, remove, set_role, ElementPlace, ElementRole, RemovedKids, StructureEditError,
};
use tinker_pdf::{
    structure, Document, DocumentEditor, FindingKind, ObjRef, StructKid, StructureWarning,
    WriteMode, WriteOptions,
};
use written_support::rewritten;

/// The objects of [`tagged`] that the edits name.
const DOCUMENT: u32 = 11;
const SECT: u32 = 12;
const PARA: u32 = 13;
const PLAIN: u32 = 14;
const LINK: u32 = 15;
const OF_A_FORM: u32 = 16;
const SPAN: u32 = 17;
const SECOND: u32 = 18;
const ALONE: u32 = 19;
const TABLE: u32 = 20;
const HEAD: u32 = 21;
const ROW: u32 = 22;
const EMPTY_HEADER: u32 = 27;

fn at(number: u32) -> ObjRef {
    ObjRef::new(number, 0)
}

fn incremental() -> WriteOptions {
    WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    }
}

/// A document of two pages. The first has a section in French, of a paragraph with a span in it,
/// another paragraph, a link and what a form draws, the page being said by the document's
/// element alone; the second a section with one paragraph, and a table of a row of headers, the
/// last with nothing in it, and a row of cells.
fn tagged() -> Vec<u8> {
    let marked = |tag: &str, mcid: u32, y: u32, text: &str| {
        format!("/{tag} <</MCID {mcid}>> BDC BT /F1 12 Tf 20 {y} Td ({text}) Tj ET EMC\n")
    };
    let first = [
        marked("Para", 0, 250, "one"),
        marked("Span", 1, 230, "two"),
        marked("P", 2, 210, "three"),
        "/Fm1 Do\n".to_owned(),
    ];
    let second = [
        marked("P", 0, 250, "five"),
        marked("TH", 1, 230, "six"),
        marked("TH", 2, 210, "seven"),
        marked("TD", 3, 190, "eight"),
        marked("TD", 4, 170, "nine"),
    ];
    let font = "/Font <</F1 9 0 R>>";
    let form = format!(
        "/Type /XObject /Subtype /Form /BBox [0 0 300 300] /StructParents 3 /Resources <<{font}>>"
    );
    let element = |entries: &str| format!("<</Type /StructElem {entries}>>").into_bytes();
    let cell = "/O /Table /Headers";
    raw_pdf(&[
        b"<</Type /Catalog /Pages 2 0 R /Lang (en) /MarkInfo <</Marked true>> /StructTreeRoot 10 0 R>>".to_vec(),
        b"<</Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /MediaBox [0 0 300 300]>>".to_vec(),
        format!("<</Type /Page /Parent 2 0 R /Contents 5 0 R /StructParents 0 /Annots [7 0 R] /Resources <<{font} /XObject <</Fm1 8 0 R>>>>>>").into_bytes(),
        format!("<</Type /Page /Parent 2 0 R /Contents 6 0 R /StructParents 1 /Resources <<{font}>>>>").into_bytes(),
        raw_stream("", first.concat().as_bytes()),
        raw_stream("", second.concat().as_bytes()),
        b"<</Type /Annot /Subtype /Link /Rect [20 100 60 120] /Border [0 0 0] /StructParent 2 /Contents (a link) /A <</S /URI /URI (https://example.org/)>>>>".to_vec(),
        raw_stream(&form, marked("P", 0, 150, "four").as_bytes()),
        b"<</Type /Font /Subtype /Type1 /BaseFont /Helvetica>>".to_vec(),
        b"<</Type /StructTreeRoot /K 11 0 R /ParentTree 28 0 R /ParentTreeNextKey 4 /IDTree 29 0 R /RoleMap <</Para /P>>>>".to_vec(),
        element("/S /Document /P 10 0 R /Pg 3 0 R /K [12 0 R 18 0 R 20 0 R]"),
        element("/S /Sect /P 11 0 R /Lang (fr) /K [13 0 R 14 0 R 15 0 R 16 0 R]"),
        element("/S /Para /P 12 0 R /K [0 17 0 R]"),
        element("/S /P /P 12 0 R /K 2"),
        element("/S /Link /P 12 0 R /K [<</Type /OBJR /Obj 7 0 R>>]"),
        element("/S /P /P 12 0 R /K [<</Type /MCR /Stm 8 0 R /MCID 0>>]"),
        element("/S /Span /P 13 0 R /K 1"),
        element("/S /Sect /P 11 0 R /Pg 4 0 R /K [19 0 R]"),
        element("/S /P /P 18 0 R /K [0]"),
        element("/S /Table /P 11 0 R /Pg 4 0 R /K [21 0 R 22 0 R]"),
        element("/S /TR /P 20 0 R /K [23 0 R 24 0 R 27 0 R]"),
        element("/S /TR /P 20 0 R /K [25 0 R 26 0 R]"),
        element("/S /TH /P 21 0 R /ID (h1) /K 1"),
        element("/S /TH /P 21 0 R /ID (h2) /K 2"),
        element(&format!("/S /TD /P 22 0 R /A <<{cell} [(h1)]>> /K 3")),
        element(&format!("/S /TD /P 22 0 R /A <<{cell} [(h2) (h3)] /ColSpan 2>> /K 4")),
        element("/S /TH /P 21 0 R /ID (h3)"),
        b"<</Nums [0 [13 0 R 17 0 R 14 0 R] 1 [19 0 R 23 0 R 24 0 R 25 0 R 26 0 R] 2 15 0 R 3 [16 0 R]]>>".to_vec(),
        b"<</Names [(h1) 23 0 R (h2) 24 0 R (h3) 27 0 R]>>".to_vec(),
    ])
}

/// What is in an element or the tree: each element by its type, its language where it states
/// one and what is in it, content by its identifier and its page, one of a form being `~`, and an
/// annotation as `@`.
fn spelled(kids: &[StructKid]) -> String {
    let kids = kids.iter().map(|kid| match kid {
        StructKid::Element(element) => {
            let language = element.lang.as_ref().map(|lang| format!(":{lang}"));
            let language = language.unwrap_or_default();
            format!("{}{language}[{}]", element.raw_type, spelled(&element.kids))
        }
        StructKid::Content {
            page, mcid, stream, ..
        } => {
            let page = page.map_or("?".to_owned(), |page| page.to_string());
            let stream = stream.map_or("", |_| "~");
            format!("{page}.{mcid}{stream}")
        }
        StructKid::Object(_) => "@".to_owned(),
    });
    kids.collect::<Vec<String>>().join(" ")
}

fn tree_of(document: &Document) -> String {
    spelled(&document.structure().expect("a tree").kids)
}

/// Whether what the parent tree says is not what the tree does.
fn disagrees(document: &Document) -> usize {
    let warnings = document.structure().expect("a tree").warnings;
    let of_it = |warning: &&StructureWarning| {
        matches!(warning, StructureWarning::ParentTreeDisagreement { .. })
    };
    warnings.iter().filter(of_it).count()
}

/// `edit` made of [`tagged`], saved behind it and as a rewrite: each reads back alike, and the
/// parent tree agrees with it; returned is the first.
#[track_caller]
fn edited(label: &str, edit: impl FnOnce(&mut DocumentEditor)) -> Document {
    let bytes = tagged();
    let document = Document::open(bytes.clone()).expect("it opens");
    let texts = |document: &Document| -> Vec<String> {
        let pages = (0..2).map(|page| document.page(page).expect("a page").text().plain_text());
        pages.collect()
    };
    assert_eq!(disagrees(&document), 0);
    let mut editor = document.editor();
    edit(&mut editor);
    let behind = rewritten(label, &bytes, editor.save(&incremental()));
    let whole = rewritten(label, &bytes, editor.save(&WriteOptions::default()));
    assert_eq!(tree_of(&behind), tree_of(&whole), "{label}");
    for saved in [&behind, &whole] {
        assert_eq!(disagrees(saved), 0, "{label}");
        assert_eq!(texts(saved), texts(&document), "{label}: the pages stay");
    }
    behind
}

/// Which element the parent tree has for each marked content of a page or a form, by the key of
/// that, and for an object.
fn claims(document: &Document) -> BTreeMap<i64, Vec<u32>> {
    let cos = document.cos();
    let root = cos.get(at(10)).expect("the root");
    let tree = cos.resolve_key(root.as_dict().expect("the root"), cos.intern(b"ParentTree"));
    let tree = tree.as_dict().expect("the parent tree").clone();
    let pairs = cos.resolve_key(&tree, cos.intern(b"Nums"));
    let pairs = pairs.as_array().expect("pairs").chunks(2);
    let number = |object: &tinker_pdf::Object| object.as_objref().map_or(0, |r| r.num);
    let pairs = pairs.map(|pair| {
        let held = cos.resolve(&pair[1]);
        let elements = match held.as_array() {
            Some(list) => list.iter().map(number).collect(),
            None => vec![number(&pair[1])],
        };
        (pair[0].as_int().expect("a key"), elements)
    });
    pairs.collect()
}

const BEFORE: &str = "Document[Sect:fr[Para[0.0 Span[0.1]] P[0.2] Link[@] P[0.0~]] \
                      Sect[P[1.0]] Table[TR[TH[1.1] TH[1.2] TH[]] TR[TD[1.3] TD[1.4]]]]";

/// Puts a link around the one that there is, object 30, and takes that out.
fn take_out_a_link_in_another(editor: &mut DocumentEditor) -> Result<(), StructureEditError> {
    let place = ElementPlace {
        parent: Some(at(SECT)),
        at: 2,
    };
    let around = add(editor, &place, &ElementRole::new("Link"))?;
    move_to(editor, at(LINK), &ElementPlace::last_in(Some(around)))?;
    remove(editor, at(LINK), RemovedKids::Kept)
}

/// Each edit reads back as the tree it makes: what was there before with the one change, and the
/// page and the language of what is moved as they were.
#[test]
fn each_edit_re_reads_through_the_structure_view() {
    type Edit = fn(&mut DocumentEditor) -> Result<(), StructureEditError>;
    assert_eq!(
        tree_of(&Document::open(tagged()).expect("it opens")),
        BEFORE
    );
    let cases: [(&str, Edit, &str, &str); 13] = [
        (
            "add a heading",
            |editor| {
                let place = ElementPlace {
                    parent: Some(at(SECT)),
                    at: 1,
                };
                add(editor, &place, &ElementRole::new("H1")).map(|_| ())
            },
            "Para[0.0 Span[0.1]] P[0.2]",
            "Para[0.0 Span[0.1]] H1[] P[0.2]",
        ),
        (
            "add between content and an element",
            |editor| {
                let place = ElementPlace {
                    parent: Some(at(PARA)),
                    at: 1,
                };
                add(editor, &place, &ElementRole::new("Quote")).map(|_| ())
            },
            "Para[0.0 Span[0.1]]",
            "Para[0.0 Quote[] Span[0.1]]",
        ),
        (
            "add to the tree itself",
            |editor| {
                let last = ElementPlace::last_in(None);
                add(editor, &last, &ElementRole::new("Part")).map(|_| ())
            },
            "TR[TD[1.3] TD[1.4]]]]",
            "TR[TD[1.3] TD[1.4]]]] Part[]",
        ),
        (
            "give another type",
            |editor| set_role(editor, at(PLAIN), &ElementRole::new("BlockQuote")),
            "P[0.2]",
            "BlockQuote[0.2]",
        ),
        (
            "give a type that is mapped to one",
            |editor| set_role(editor, at(PLAIN), &ElementRole::new("Para")),
            "P[0.2]",
            "Para[0.2]",
        ),
        (
            "move within its parent, itself not counted",
            |editor| {
                let place = ElementPlace {
                    parent: Some(at(SECT)),
                    at: 1,
                };
                move_to(editor, at(PARA), &place)
            },
            "Para[0.0 Span[0.1]] P[0.2]",
            "P[0.2] Para[0.0 Span[0.1]]",
        ),
        (
            "move to a place of another page and another language",
            |editor| {
                let place = ElementPlace {
                    parent: Some(at(SECOND)),
                    at: 0,
                };
                move_to(editor, at(PLAIN), &place)
            },
            "P[0.2] Link[@] P[0.0~]] Sect[P[1.0]]",
            "Link[@] P[0.0~]] Sect[P:fr[0.2] P[1.0]]",
        ),
        (
            "move into one of another language",
            |editor| move_to(editor, at(ALONE), &ElementPlace::last_in(Some(at(SECT)))),
            "Link[@] P[0.0~]] Sect[P[1.0]]",
            "Link[@] P[0.0~] P:en[1.0]] Sect[]",
        ),
        (
            "move a row",
            |editor| {
                move_to(
                    editor,
                    at(ROW),
                    &ElementPlace {
                        parent: Some(at(TABLE)),
                        at: 0,
                    },
                )
            },
            "TR[TH[1.1] TH[1.2] TH[]] TR[TD[1.3] TD[1.4]]",
            "TR[TD[1.3] TD[1.4]] TR[TH[1.1] TH[1.2] TH[]]",
        ),
        (
            "take out a span and keep its text",
            |editor| remove(editor, at(SPAN), RemovedKids::Kept),
            "Para[0.0 Span[0.1]]",
            "Para[0.0 0.1]",
        ),
        (
            "take out a section and keep what is in it",
            |editor| remove(editor, at(SECT), RemovedKids::Kept),
            "Sect:fr[Para[0.0 Span[0.1]] P[0.2] Link[@] P[0.0~]]",
            "Para:fr[0.0 Span[0.1]] P:fr[0.2] Link:fr[@] P:fr[0.0~]",
        ),
        (
            "take out what has the content of a form",
            |editor| remove(editor, at(OF_A_FORM), RemovedKids::Kept),
            "Link[@] P[0.0~]]",
            "Link[@] 0.0~]",
        ),
        (
            "take out a link that is in another, which has its annotation then",
            take_out_a_link_in_another,
            "P[0.2] Link[@] P[0.0~]",
            "P[0.2] Link[@] P[0.0~]",
        ),
    ];
    for (label, edit, was, is) in cases {
        assert_eq!(BEFORE.matches(was).count(), 1, "{label}");
        let saved = edited(label, |editor| edit(editor).expect(label));
        assert_eq!(tree_of(&saved), BEFORE.replacen(was, is, 1), "{label}");
        assert_eq!(structure::check(&saved).faults, [], "{label}");
    }
}

/// What an element that is taken out had of a page is, by the parent tree, of the one that has
/// it now: marked content of a page and of a form, and an annotation.
#[test]
fn the_parent_tree_has_the_content_of_one_taken_out_for_its_parent() {
    let before = claims(&Document::open(tagged()).expect("it opens"));
    let cases = [
        (SPAN, 0, vec![PARA, PARA, PLAIN]),
        (PLAIN, 0, vec![PARA, SPAN, SECT]),
        (ALONE, 1, vec![SECOND, 23, 24, 25, 26]),
        (OF_A_FORM, 3, vec![SECT]),
    ];
    for (element, key, expected) in cases {
        let kept = RemovedKids::Kept;
        let saved = edited("taken out", |editor| {
            remove(editor, at(element), kept).expect("out")
        });
        let mut claimed = before.clone();
        claimed.insert(key, expected);
        assert_eq!(claims(&saved), claimed, "{element}");
        assert!(saved
            .cos()
            .get(at(element))
            .is_ok_and(|gone| gone.is_null()));
    }
    let saved = edited("a link out", |editor| {
        take_out_a_link_in_another(editor).expect("out");
    });
    let mut claimed = before.clone();
    claimed.insert(2, vec![30]);
    assert_eq!(claims(&saved), claimed);
    // One that is moved has its content as before, and one that is empty has none.
    let moved = edited("moved", |editor| {
        let last = ElementPlace::last_in(Some(at(SECOND)));
        move_to(editor, at(PARA), &last).expect("moved");
    });
    assert_eq!(claims(&moved), before);
}

/// The identifier of a header goes with it: the tree of identifiers has it no longer, and the
/// cell that named it names what is left, its other attributes with it. Its row is short of a
/// cell then, as it was asked to be, which is for the check to say. An element that another
/// refers to by its `/Ref` is not referred to any more.
#[test]
fn what_names_an_element_names_it_no_longer_once_it_is_out() {
    let saved = edited("a header out", |editor| {
        remove(editor, at(EMPTY_HEADER), RemovedKids::Removed).expect("out");
    });
    assert_eq!(
        tree_of(&saved),
        BEFORE.replacen("TH[1.2] TH[]]", "TH[1.2]]", 1)
    );
    let short = StructureFaultKind::ShortRow {
        filled: 2,
        columns: 3,
    };
    let faults = structure::check(&saved).faults.into_iter();
    let faults: Vec<_> = faults.map(|fault| (fault.element, fault.kind)).collect();
    assert_eq!(faults, [(Some(at(HEAD)), short)]);
    let tree = saved.structure().expect("a tree");
    let cells = tree
        .elements()
        .into_iter()
        .filter(|cell| cell.raw_type == "TD");
    let cells: Vec<_> = cells.filter_map(|cell| cell.table.clone()).collect();
    assert_eq!(cells[0].headers, [b"h1".to_vec()]);
    assert_eq!(cells[1].headers, [b"h2".to_vec()]);
    assert_eq!(cells[1].col_span, Some(2));
    assert!(tree.element_by_id(b"h1").is_some());
    let named = saved.cos().get(at(29)).expect("the tree of identifiers");
    let named = tinker_pdf::inspect::spelled(&saved, &named);
    assert!(named.contains("h2") && !named.contains("h3"), "{named}");

    let text = String::from_utf8(tagged()).expect("ASCII");
    let text = text.replacen("%PDF-1.7", "%PDF-2.0", 1);
    let text = text.replacen("/S /P /P 18 0 R", "/S /P /Ref [17 0 R 14 0 R] /P 18 0 R", 1);
    let document = Document::open(text.clone().into_bytes()).expect("it opens");
    let mut editor = document.editor();
    remove(&mut editor, at(SPAN), RemovedKids::Kept).expect("out");
    let saved = rewritten(
        "a reference out",
        text.as_bytes(),
        editor.save(&incremental()),
    );
    let refers = saved.cos().get(at(ALONE)).expect("the element");
    let refers = tinker_pdf::inspect::spelled(&saved, &refers);
    assert!(
        refers.contains("/Ref [14 0 R]") || refers.contains("/Ref[14 0 R]"),
        "{refers}"
    );
}

/// What would leave the tree no tree, or an element where its type does not belong, is refused by
/// name and changes nothing.
#[test]
fn what_may_not_be_is_refused_and_changes_nothing() {
    type Edit = Box<dyn Fn(&mut DocumentEditor) -> Result<(), StructureEditError>>;
    let adds = |parent: Option<u32>, kind: &str| -> Edit {
        let role = ElementRole::new(kind);
        let place = ElementPlace::last_in(parent.map(at));
        Box::new(move |editor| add(editor, &place, &role).map(|_| ()))
    };
    let moves = |element: u32, parent: Option<u32>| -> Edit {
        let place = ElementPlace::last_in(parent.map(at));
        Box::new(move |editor| move_to(editor, at(element), &place))
    };
    let is = |element: u32, kind: &str| -> Edit {
        let role = ElementRole::new(kind);
        Box::new(move |editor| set_role(editor, at(element), &role))
    };
    let out = |element: u32, kids: RemovedKids| -> Edit {
        Box::new(move |editor| remove(editor, at(element), kids))
    };
    let parent = |element: &str, parent: &str| {
        StructureEditError::NotAdmitted(FindingKind::StructureParentNotAdmitted {
            element: element.to_owned(),
            parent: parent.to_owned(),
        })
    };
    let kid = |element: &str, kid: &str| {
        StructureEditError::NotAdmitted(FindingKind::StructureKidNotAdmitted {
            element: element.to_owned(),
            kid: kid.to_owned(),
        })
    };
    let bodiless = StructureEditError::NotAdmitted(FindingKind::TableBodyMissing {
        beside: "THead".to_owned(),
    });
    let of_a_link = |kind: &str| {
        StructureEditError::NotAdmitted(FindingKind::AnnotationNotEnclosed {
            subtype: "Link".to_owned(),
            expected: "Link".to_owned(),
            enclosing: Some(kind.to_owned()),
        })
    };
    let content = |kind: &str| StructureEditError::ContentNotAdmitted(kind.to_owned());
    let (kept, whole) = (RemovedKids::Kept, RemovedKids::Removed);
    let foreign = ElementRole {
        kind: "P".to_owned(),
        namespace: Some("https://example.org/ns".to_owned()),
    };
    let of_a_namespace = foreign.clone();
    let cases: Vec<(Edit, StructureEditError)> = vec![
        (moves(SECT, Some(PARA)), StructureEditError::Cycle(at(SECT))),
        (moves(SECT, Some(SECT)), StructureEditError::Cycle(at(SECT))),
        (adds(Some(SECT), "TD"), parent("TD", "Sect")),
        (adds(None, "LI"), parent("LI", "StructTreeRoot")),
        (adds(Some(ROW), "P"), kid("TR", "P")),
        (adds(Some(TABLE), "THead"), bodiless),
        (moves(ROW, Some(DOCUMENT)), parent("TR", "Document")),
        (moves(PLAIN, Some(TABLE)), kid("Table", "P")),
        (is(TABLE, "Sect"), parent("TR", "Sect")),
        (is(EMPTY_HEADER, "TR"), parent("TR", "TR")),
        (is(PLAIN, "TR"), content("TR")),
        (is(PARA, "L"), kid("L", "Span")),
        (is(PLAIN, "L"), content("L")),
        (out(HEAD, kept), parent("TH", "Table")),
        (out(23, kept), content("TR")),
        (out(LINK, kept), of_a_link("Sect")),
        (is(LINK, "Span"), of_a_link("Span")),
        (out(ROW, whole), StructureEditError::HasContent(at(ROW))),
        (out(LINK, whole), StructureEditError::HasContent(at(LINK))),
        (out(10, kept), StructureEditError::NotInTree(at(10))),
        (moves(3, None), StructureEditError::NotInTree(at(3))),
        (adds(Some(99), "P"), StructureEditError::NotInTree(at(99))),
        (
            adds(Some(SECT), "Verse"),
            StructureEditError::NoRole(ElementRole::new("Verse")),
        ),
        (
            is(PLAIN, ""),
            StructureEditError::NoRole(ElementRole::new("")),
        ),
        (
            Box::new(move |editor| set_role(editor, at(PLAIN), &of_a_namespace)),
            StructureEditError::NoNamespace("https://example.org/ns".to_owned()),
        ),
    ];
    let document = Document::open(tagged()).expect("it opens");
    for (edit, why) in cases {
        let mut editor = document.editor();
        editor.keep_journal();
        let untouched = editor.save(&incremental());
        assert_eq!(edit(&mut editor), Err(why.clone()));
        assert!(editor.save(&incremental()) == untouched, "{why}");
        assert_eq!(editor.undo(), None, "{why}");
        assert!(!why.to_string().is_empty());
    }

    // Content that is directly in one that goes to the root would be the root's.
    let mut editor = document.editor();
    move_to(&mut editor, at(PLAIN), &ElementPlace::last_in(None)).expect("to the root");
    let refused = remove(&mut editor, at(PLAIN), RemovedKids::Kept);
    assert_eq!(refused, Err(content("StructTreeRoot")));

    let untagged = "%PDF-1.7\n1 0 obj\n<</Type /Catalog /Pages 2 0 R>>\nendobj\n2 0 obj\n\
                    <</Type /Pages /Kids [3 0 R] /Count 1>>\nendobj\n3 0 obj\n<</Type /Page \
                    /Parent 2 0 R /MediaBox [0 0 9 9]>>\nendobj\ntrailer\n<</Root 1 0 R>>\n";
    let untagged = Document::open(untagged.as_bytes().to_vec()).expect("it opens");
    let last = ElementPlace::last_in(None);
    let refused = add(&mut untagged.editor(), &last, &ElementRole::new("P"));
    assert_eq!(refused, Err(StructureEditError::NoStructure));
}

/// What was not right before an edit is not held against it, and may be mended by it; it is not
/// made worse.
#[test]
fn an_edit_answers_for_what_it_adds_alone() {
    // A paragraph that stands in the table already.
    let text = String::from_utf8(tagged()).expect("ASCII");
    let text = text.replacen("/K [21 0 R 22 0 R]", "/K [21 0 R 22 0 R 19 0 R]", 1);
    let text = text.replacen("/P 18 0 R /K [0]", "/P 20 0 R /K [0]", 1);
    let text = text.replacen("/Pg 4 0 R /K [19 0 R]", "/Pg 4 0 R", 1);
    let document = Document::open(text.into_bytes()).expect("it opens");
    let mut editor = document.editor();
    let row = add(
        &mut editor,
        &ElementPlace::last_in(Some(at(TABLE))),
        &ElementRole::new("TR"),
    );
    let row = row.expect("the paragraph is not of this edit");
    let into = ElementPlace::last_in(Some(at(TABLE)));
    let refused = add(&mut editor, &into, &ElementRole::new("Span"));
    assert!(matches!(refused, Err(StructureEditError::NotAdmitted(_))));
    move_to(
        &mut editor,
        at(ALONE),
        &ElementPlace::last_in(Some(at(SECOND))),
    )
    .expect("mended");
    remove(&mut editor, row, RemovedKids::Removed).expect("nothing is in it");
    let bytes = document.cos().bytes();
    let saved = rewritten("mended", bytes, editor.save(&incremental()));
    assert_eq!(tree_of(&saved), BEFORE);
}

/// A type is of a namespace that the document has (ISO 32000-2 14.7.4): one of a standard one, or
/// one that the namespace maps to a standard type; and one it has no role for is refused.
#[test]
fn a_type_of_a_namespace_has_a_role_in_it() {
    let text = String::from_utf8(tagged()).expect("ASCII");
    let text = text.replacen("%PDF-1.7", "%PDF-2.0", 1);
    let spaces = "/Namespaces [<</Type /Namespace /NS (http://iso.org/pdf2/ssn)>> 30 0 R 31 0 R]";
    let text = text.replacen(
        "/RoleMap <</Para /P>>",
        &format!("/RoleMap <</Para /P>> {spaces}"),
        1,
    );
    let own =
        "30 0 obj\n<</Type /Namespace /NS (https://example.org/ns) /RoleMapNS <</verse /P>>>>\n\
               endobj\n31 0 obj\n<</Type /Namespace /NS (http://iso.org/pdf2/ssn)>>\nendobj\n";
    let text = text.replacen("xref\n", &format!("{own}xref\n"), 1);
    let document = Document::open(text.clone().into_bytes()).expect("it opens");
    let of = |kind: &str, uri: &str| ElementRole {
        kind: kind.to_owned(),
        namespace: Some(uri.to_owned()),
    };
    let (standard, other) = ("http://iso.org/pdf2/ssn", "https://example.org/ns");
    let mut editor = document.editor();
    set_role(&mut editor, at(PLAIN), &of("Title", standard)).expect("a type of 2.0");
    set_role(&mut editor, at(ALONE), &of("verse", other)).expect("it is a paragraph");
    let refused = of("stanza", other);
    let refusal = set_role(&mut editor, at(SPAN), &refused);
    assert_eq!(refusal, Err(StructureEditError::NoRole(refused)));
    let saved = rewritten("namespaces", text.as_bytes(), editor.save(&incremental()));
    let tree = saved.structure().expect("a tree");
    let of = |number: u32| {
        let elements = tree.elements().into_iter();
        let mut elements = elements.filter(|element| element.reference == Some(at(number)));
        let element = elements.next().expect("the element");
        (
            element.raw_type.clone(),
            element.standard_type.clone(),
            element.namespace.clone(),
        )
    };
    let stated =
        |kind: &str, is: &str, uri: &str| (kind.to_owned(), is.to_owned(), Some(uri.to_owned()));
    assert_eq!(of(PLAIN), stated("Title", "Title", standard));
    assert_eq!(of(ALONE), stated("verse", "P", other));
    // Back to a type of no namespace, which the element then names none for.
    let mut editor = saved.editor();
    set_role(&mut editor, at(ALONE), &ElementRole::new("P")).expect("a type of 1.7");
    let bytes = saved.cos().bytes().to_vec();
    let saved = rewritten("no namespace", &bytes, editor.save(&incremental()));
    let elements = saved.structure().expect("a tree");
    let elements = elements.elements().into_iter();
    let mut elements = elements.filter(|element| element.reference == Some(at(ALONE)));
    assert_eq!(
        elements
            .next()
            .and_then(|element| element.namespace.clone()),
        None
    );
}

/// Elements in one another as deep as they are read: one more is refused, added or moved.
#[test]
fn a_tree_is_as_deep_as_it_is_read() {
    let deep = 256;
    let mut objects = vec![
        b"<</Type /Catalog /Pages 2 0 R /StructTreeRoot 4 0 R>>".to_vec(),
        b"<</Type /Pages /Kids [3 0 R] /Count 1>>".to_vec(),
        b"<</Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] /Resources <<>>>>".to_vec(),
        format!("<</Type /StructTreeRoot /K [5 0 R {} 0 R]>>", 5 + deep).into_bytes(),
    ];
    for level in 0..deep {
        let (own, next) = (5 + level, 6 + level);
        let kids = if level + 1 < deep {
            format!("/K {next} 0 R")
        } else {
            String::new()
        };
        let element = format!("<</Type /StructElem /S /Sect /P {} 0 R {kids}>>", own - 1);
        objects.push(element.into_bytes());
    }
    let two = 5 + deep;
    objects
        .push(format!("<</Type /StructElem /S /Sect /P 4 0 R /K {} 0 R>>", two + 1).into_bytes());
    objects.push(format!("<</Type /StructElem /S /P /P {two} 0 R>>").into_bytes());
    let document = Document::open(raw_pdf(&objects)).expect("it opens");
    let mut editor = document.editor();
    let within = |level: u32| ElementPlace::last_in(Some(at(4 + level)));
    let role = ElementRole::new("P");
    assert_eq!(
        add(&mut editor, &within(256), &role),
        Err(StructureEditError::TooDeep)
    );
    assert_eq!(
        move_to(&mut editor, at(two), &within(255)),
        Err(StructureEditError::TooDeep)
    );
    move_to(&mut editor, at(two), &within(254)).expect("two more are as deep as is read");
    add(&mut editor, &within(255), &role).expect("one more is, too");
}

/// How often each rule of PDF/UA is broken, and each kind of fault is in the tree, but for a row
/// that is short of a cell, which is what taking one out asks for.
fn faults(document: &Document) -> BTreeMap<String, usize> {
    let mut faults = BTreeMap::new();
    let mut count = |fault: String| *faults.entry(fault).or_insert(0) += 1;
    for finding in document.validate_pdfua().findings {
        count(format!(
            "{} {:?}",
            finding.clause,
            std::mem::discriminant(&finding.kind)
        ));
    }
    let of_the_tree = structure::check(document).faults.into_iter();
    let is_short = |kind: &StructureFaultKind| matches!(kind, StructureFaultKind::ShortRow { .. });
    for fault in of_the_tree.filter(|fault| !is_short(&fault.kind)) {
        count(format!("{:?}", std::mem::discriminant(&fault.kind)));
    }
    (0..disagrees(document)).for_each(|_| count("the parent tree".to_owned()));
    faults
}

/// A page with a list in a list, a table with a head and a caption, a quotation and a link.
const PAGE: &str = "<!DOCTYPE html>\n<html lang=\"en\"><head><title>T</title></head><body>\
    <h1>A title</h1><p>Some <em>words</em> and a <a href=\"https://example.org/\">link</a>.</p>\
    <ul><li>One</li><li>Two<ol><li>Three</li><li>Four</li></ol></li></ul>\
    <blockquote><p>A quotation.</p></blockquote>\
    <table><caption>Two numbers</caption>\
    <thead><tr><th id=\"k\">Key</th><th>Value</th></tr></thead>\
    <tbody><tr><td headers=\"k\">a</td><td>1</td></tr><tr><td>b</td><td>2</td></tr></tbody>\
    </table><p>The end.</p></body></html>";

/// The tagged documents there are: [`tagged`], [`PAGE`] and the committed ones that have a
/// structure tree, each by its name and as a PDF file.
fn tagged_documents() -> Vec<(String, Vec<u8>)> {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata");
    let listed = [root.to_owned(), format!("{root}/formats")];
    let listed = listed
        .iter()
        .flat_map(|of| std::fs::read_dir(of).expect("committed"));
    let mut paths: Vec<_> = listed
        .map(|entry| entry.expect("an entry").path())
        .collect();
    paths.sort();
    let committed = paths.into_iter().filter(|path| path.is_file());
    let committed = committed.map(|path| {
        let bytes = std::fs::read(&path).expect("it reads");
        (path.display().to_string(), bytes)
    });
    let own = [
        ("the fixture".to_owned(), tagged()),
        ("the page".to_owned(), PAGE.as_bytes().to_vec()),
    ];
    let read = own.into_iter().chain(committed);
    let read = read.filter_map(|(name, bytes)| {
        let document = Document::open(bytes).ok()?;
        let is_tagged = !document.is_encrypted() && document.structure().is_some();
        is_tagged.then(|| (name, document.cos().bytes().to_vec()))
    });
    read.collect()
}

/// Every edit there is, made of the elements of each committed document that is tagged, one at a
/// time: whatever the rules that a tagged document is held to find then, they found before.
#[cfg(feature = "full")]
#[test]
fn every_edit_of_a_committed_document_leaves_it_as_right_as_it_was() {
    type Edit = fn(&mut DocumentEditor, ObjRef, ObjRef) -> Result<(), StructureEditError>;
    let edits: [(&str, Edit); 5] = [
        ("add", |editor, element, _| {
            let place = ElementPlace::last_in(Some(element));
            add(editor, &place, &ElementRole::new("NonStruct")).map(|_| ())
        }),
        ("set the role", |editor, element, _| {
            set_role(editor, element, &ElementRole::new("Div"))
        }),
        ("move", |editor, element, parent| {
            move_to(editor, element, &ElementPlace::last_in(Some(parent)))
        }),
        ("take out", |editor, element, _| {
            remove(editor, element, RemovedKids::Kept)
        }),
        ("add and take out whole", |editor, element, _| {
            let place = ElementPlace::last_in(Some(element));
            let new = add(editor, &place, &ElementRole::new("NonStruct"))?;
            remove(editor, new, RemovedKids::Removed)
        }),
    ];
    let mut made = [0; 5];
    let documents = tagged_documents();
    let names: Vec<&str> = documents.iter().map(|(name, _)| name.as_str()).collect();
    for committed in ["book.epub", "page.html", "story.fb2"] {
        let is_there = names.iter().any(|name| name.ends_with(committed));
        assert!(is_there, "{committed} is not among {names:?}");
    }
    for (path, bytes) in documents {
        let document = Document::open(bytes.clone()).expect("it opens");
        let before = faults(&document);
        let tree = document.structure().expect("a tree");
        // What a heading is in order after is not a matter of the tree.
        let elements = tree.elements().into_iter().filter(|element| {
            let has_a_heading = |element: &&tinker_pdf::StructElement| {
                let kind = element.standard_type.as_str();
                kind.starts_with('H')
            };
            let mut open = vec![*element];
            while let Some(element) = open.pop() {
                if has_a_heading(&element) {
                    return false;
                }
                open.extend(element.kids.iter().filter_map(|kid| match kid {
                    StructKid::Element(kid) => Some(&**kid),
                    _ => None,
                }));
            }
            true
        });
        let elements: Vec<ObjRef> = elements.filter_map(|element| element.reference).collect();
        let step = elements.len().div_ceil(40).max(1);
        for element in elements.into_iter().step_by(step) {
            let cos = document.cos();
            let parent = cos.get(element).expect("an element");
            let parent = parent
                .as_dict()
                .and_then(|dict| dict.get(cos.intern(b"P")).cloned());
            let parent = parent
                .and_then(|parent| parent.as_objref())
                .expect("its parent");
            for (at, (label, edit)) in edits.iter().enumerate() {
                let mut editor = document.editor();
                if edit(&mut editor, element, parent).is_err() {
                    continue;
                }
                made[at] += 1;
                let label = format!("{path}: {label} {element:?}");
                let saved = rewritten(&label, &bytes, editor.save(&incremental()));
                for (fault, count) in faults(&saved) {
                    let had = before.get(&fault).copied().unwrap_or(0);
                    assert!(count <= had, "{label}: {fault}, {count} for {had}");
                }
            }
        }
    }
    assert!(made.iter().all(|made| *made > 0), "{made:?}");
}
