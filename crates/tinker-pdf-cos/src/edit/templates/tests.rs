//! Pages of several templates, fields that keep their names, and pages that are looks.

use std::sync::Arc;

use super::*;
use crate::doc::CosDocument;
use crate::form::Field;
use crate::warn::WarningKind;
use crate::write::{write_object, WriteMode, WriteOptions};
use crate::written_support::rewritten;

/// A document of `objects`, the first of them its catalogue, whose next object is 100.
pub(super) fn document(objects: &[(u32, &str)]) -> Arc<CosDocument> {
    let mut file = String::from("%PDF-1.7\n");
    for (number, object) in objects {
        file.push_str(&format!("{number} 0 obj\n{object}\nendobj\n"));
    }
    file.push_str("99 0 obj\nnull\nendobj\ntrailer\n<< /Root 1 0 R >>\n%%EOF\n");
    Arc::new(CosDocument::open(file.into_bytes()).expect("it opens"))
}

pub(super) fn editor(objects: &[(u32, &str)]) -> DocumentEditor {
    DocumentEditor::new(document(objects))
}

pub(super) fn at(number: u32) -> ObjRef {
    ObjRef::new(number, 0)
}

/// The template at `number`, called `name`, whose fields are called otherwise on the page.
pub(super) fn renamed(number: u32, name: &str) -> LaidTemplate {
    LaidTemplate {
        other: None,
        template: Some(at(number)),
        name: name.as_bytes().to_vec(),
        is_renamed: true,
    }
}

/// The same whose fields keep their names.
pub(super) fn kept(number: u32, name: &str) -> LaidTemplate {
    LaidTemplate {
        is_renamed: false,
        ..renamed(number, name)
    }
}

/// What object `number` is by now, as it is written.
pub(super) fn written(editor: &DocumentEditor, number: u32) -> String {
    let object = editor.get(at(number)).expect("the object");
    let mut out = Vec::new();
    write_object(&mut out, &object, editor.document().names_table());
    String::from_utf8(out).expect("it is text")
}

/// What the page at `page` draws.
fn drawn(editor: &DocumentEditor, page: ObjRef) -> String {
    let content = editor.joined_contents(page).bytes;
    String::from_utf8(content).expect("operators")
}

/// What the look of the widget at `widget` draws, where it has one.
pub(super) fn shows(editor: &DocumentEditor, widget: u32) -> Option<String> {
    let widget = editor.dictionary_at(at(widget)).expect("a widget").1;
    let looks = Resolve::resolve_key(editor, &widget, editor.intern(b"AP"));
    let look = looks.as_dict()?.get_ref(editor.intern(b"N"))?;
    let look = editor.stream_bytes(look).expect("content");
    Some(String::from_utf8(look).expect("operators"))
}

/// Saved in both ways the document is one that reads as it was written.
pub(super) fn holds(editor: &DocumentEditor) {
    for mode in [WriteMode::Incremental, WriteMode::Rewrite] {
        let saved = editor.save(&WriteOptions {
            mode,
            ..WriteOptions::default()
        });
        let input = editor.document().bytes();
        let saved = rewritten(&format!("saved as {mode:?}"), input, &saved);
        assert_eq!(crate::pages::count(&saved), editor.page_count());
    }
}

pub(super) fn names(editor: &DocumentEditor) -> Vec<String> {
    let fields = editor.fields().into_iter();
    fields.map(|field| field.name).collect()
}

pub(super) fn named(editor: &DocumentEditor, name: &str) -> Field {
    let mut fields = editor.fields().into_iter();
    fields.find(|field| field.name == name).expect("a field")
}

/// A page of several templates is the first of them, and what each of the others draws is
/// drawn over that by a form of its own: within what is shown of it, in the space of the page,
/// and there once however often it is laid. Its annotations are those of all of them.
#[test]
fn several_templates_are_one_page() {
    let mut editor = editor(&[
        (1, "<< /Type /Catalog /Pages 2 0 R >>"),
        (
            2,
            "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 90 90] >>",
        ),
        (3, "<< /Type /Page /Parent 2 0 R >>"),
        (
            4,
            "<< /Type /Template /MediaBox [0 0 50 60] /Contents [10 0 R 11 0 R] \
             /Annots 20 0 R /Resources << /XObject 12 0 R >> /AA << /O 24 0 R >> >>",
        ),
        (
            5,
            "<< /Type /Template /MediaBox [0 0 200 200] /CropBox [-10 10 110 110] /Rotate 90 \
             /UserUnit 2 /Group << /S /Transparency >> /Contents 14 0 R \
             /Resources << /XObject << /Fm 13 0 R >> >> /Annots [23 0 R] >>",
        ),
        (
            6,
            "<< /Type /Template /MediaBox [0 0 9 9] /Annots [25 0 R] >>",
        ),
        (10, "<< /Length 10 >>\nstream\n1 0 0 rg q\nendstream"),
        (11, "<< /Length 12 >>\nstream\n0 0 9 9 re f\nendstream"),
        (12, "<< /Template0 13 0 R >>"),
        (
            13,
            "<< /Type /XObject /Subtype /Form /BBox [0 0 9 9] /Length 1 >>\nstream\nn\nendstream",
        ),
        (14, "<< /Length 6 >>\nstream\n/Fm Do\nendstream"),
        (20, "[21 0 R 22 0 R]"),
        (
            21,
            "<< /Type /Annot /Subtype /Text /Rect [0 0 9 9] /P 4 0 R /Popup 22 0 R >>",
        ),
        (
            22,
            "<< /Type /Annot /Subtype /Popup /Rect [0 0 9 9] /P 4 0 R /Parent 21 0 R >>",
        ),
        (
            23,
            "<< /Type /Annot /Subtype /Link /Rect [0 0 9 9] /P 5 0 R /Dest [5 0 R /Fit] >>",
        ),
        (24, "<< /S /GoTo /D [4 0 R /Fit] >>"),
        (25, "<< /Type /Annot /Subtype /Square /Rect [0 0 9 9] >>"),
    ]);
    let page = [
        renamed(4, "A"),
        renamed(5, "B"),
        renamed(6, "C"),
        renamed(5, "B"),
    ];
    let made = editor.make_pages(&[page.to_vec()], &mut [], &mut { usize::MAX });
    let [MadePage {
        page: Some(page),
        templates,
    }] = made.pages.as_slice()
    else {
        panic!("one page: {made:?}");
    };
    // None has a field, and so none has anything in front of one.
    assert_eq!(templates, &vec![Ok(MadeTemplate::default()); 4]);
    assert_eq!(editor.page_refs(), [at(3), *page]);
    assert_eq!(page.num, 100);
    for (number, expected) in [
        (
            100,
            "<</Type /Page/MediaBox [0 0 50 60]/Contents [109 0 R 10 0 R 11 0 R 108 0 R]\
             /Resources <</XObject <</Template0 13 0 R/Template1 104 0 R>>>>/AA <</O 103 0 R>>\
             /TemplateInstantiated /A/Annots [101 0 R 102 0 R 105 0 R 106 0 R 107 0 R]>>",
        ),
        (
            101,
            "<</Type /Annot/Subtype /Text/Rect [0 0 9 9]/P 100 0 R/Popup 102 0 R>>",
        ),
        (
            102,
            "<</Type /Annot/Subtype /Popup/Rect [0 0 9 9]/P 100 0 R/Parent 101 0 R>>",
        ),
        (103, "<</S /GoTo/D [100 0 R /Fit]>>"),
        // A link to a template goes to the page that it is on.
        (
            105,
            "<</Type /Annot/Subtype /Link/Rect [0 0 9 9]/P 100 0 R/Dest [100 0 R /Fit]>>",
        ),
        (106, "<</Type /Annot/Subtype /Square/Rect [0 0 9 9]>>"),
        (
            107,
            "<</Type /Annot/Subtype /Link/Rect [0 0 9 9]/P 100 0 R/Dest [100 0 R /Fit]>>",
        ),
    ] {
        assert_eq!(written(&editor, number), expected, "{number}");
    }
    let over = "/Template1 Do\n/Template1 Do\n";
    assert_eq!(
        drawn(&editor, *page),
        format!("q\n\n1 0 0 rg q\n0 0 9 9 re f\n\nQ\nQ\n{over}\n")
    );
    assert_eq!(
        written(&editor, 104),
        "<</Type /XObject/Subtype /Form/BBox [0 10 110 110]\
         /Resources <</XObject <</Fm 13 0 R>>>>/Group <</S /Transparency>>>>"
    );
    holds(&editor);
}

/// A form whose fields are on two templates, `K` (4) and `L` (6): on `K` one that is its own
/// widget (10), which the structure tree has (50 to 52); two buttons of one of which a page has
/// the third (20, 11, 12, 13); one that is calculated (22), beneath another (21); one to sign
/// (23); one whose one widget has no name of its own (24, 25), which 12.7.3.2 has be a
/// representation of it; and a button that hides the first and resets it (26). On `L` are those
/// that the form does not have: one of the name of the first (30), one of the name of the
/// buttons that is none of their kind (31), and one that is calculated, beneath another (32,
/// 33).
fn of_two_templates() -> DocumentEditor {
    editor(&[
        (
            1,
            "<< /Type /Catalog /Pages 2 0 R /AcroForm 5 0 R /StructTreeRoot 50 0 R \
             /Names << /Templates << /Names [(K) 4 0 R (L) 6 0 R] >> >> >>",
        ),
        (
            2,
            "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 90 90] >>",
        ),
        (3, "<< /Type /Page /Parent 2 0 R /Annots [13 0 R] >>"),
        (
            4,
            "<< /Type /Template /MediaBox [0 0 90 90] /StructParents 0 \
             /Annots [10 0 R 11 0 R 12 0 R 22 0 R 23 0 R 25 0 R 26 0 R] >>",
        ),
        (
            5,
            "<< /Fields [10 0 R 20 0 R 21 0 R 23 0 R 24 0 R 26 0 R] /CO [22 0 R 32 0 R] \
             /DA (/Helv 10 Tf 0 g) /DR << /Font << /Helv 8 0 R >> >> >>",
        ),
        (
            6,
            "<< /Type /Template /MediaBox [0 0 90 90] /Annots [30 0 R 31 0 R 32 0 R] >>",
        ),
        (
            8,
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
        ),
        (
            10,
            "<< /Type /Annot /Subtype /Widget /P 4 0 R /Rect [0 0 40 10] /T (name) /FT /Tx \
             /V (Ada) /StructParent 1 >>",
        ),
        (
            11,
            "<< /Subtype /Widget /P 4 0 R /Rect [0 20 9 29] /Parent 20 0 R /AS /Off \
             /AP << /N << /a 14 0 R /Off 15 0 R >> >> >>",
        ),
        (
            12,
            "<< /Subtype /Widget /P 4 0 R /Rect [20 20 29 29] /Parent 20 0 R /AS /b \
             /AP << /N << /b 14 0 R /Off 15 0 R >> >> >>",
        ),
        (
            13,
            "<< /Subtype /Widget /P 3 0 R /Rect [40 20 49 29] /Parent 20 0 R /AS /Off \
             /AP << /N << /c 14 0 R /Off 15 0 R >> >> >>",
        ),
        (
            14,
            "<< /Subtype /Form /BBox [0 0 9 9] /Length 12 >>\nstream\n0 0 9 9 re f\nendstream",
        ),
        (
            15,
            "<< /Subtype /Form /BBox [0 0 9 9] /Length 0 >>\nstream\n\nendstream",
        ),
        (
            20,
            "<< /T (pay) /FT /Btn /Ff 49152 /V /b /Opt [(cash) (card) (none)] \
             /Kids [11 0 R 12 0 R 13 0 R] >>",
        ),
        (21, "<< /T (g) /Kids [22 0 R] >>"),
        (
            22,
            "<< /Subtype /Widget /P 4 0 R /Rect [0 40 40 50] /T (sum) /FT /Tx /Parent 21 0 R \
             /AA << /C 27 0 R >> >>",
        ),
        (
            23,
            "<< /Subtype /Widget /P 4 0 R /Rect [0 60 40 70] /T (sign) /FT /Sig >>",
        ),
        (24, "<< /T (one) /Kids [25 0 R] >>"),
        (
            25,
            "<< /Subtype /Widget /P 4 0 R /Rect [50 0 90 10] /FT /Tx /V (1) /Parent 24 0 R >>",
        ),
        (
            26,
            "<< /Subtype /Widget /P 4 0 R /Rect [50 40 90 50] /T (go) /FT /Btn /Ff 65536 \
             /A << /S /Hide /T [10 0 R (sign)] /Next << /S /ResetForm /Fields [10 0 R 22 0 R \
             (sign)] >> >> >>",
        ),
        (27, "<< /S /JavaScript /JS (event.value = 1) >>"),
        (
            30,
            "<< /Subtype /Widget /P 6 0 R /Rect [0 0 80 20] /T (name) /FT /Tx /V (Eve) \
             /DA (/Helv 7 Tf 1 g) >>",
        ),
        (
            31,
            "<< /Subtype /Widget /P 6 0 R /Rect [0 30 80 40] /T (pay) /FT /Tx /V (much) >>",
        ),
        (
            32,
            "<< /Subtype /Widget /P 6 0 R /Rect [0 60 80 70] /T (more) /FT /Tx /Parent 33 0 R >>",
        ),
        (33, "<< /T (new) /V (own) /Q 1 >>"),
        (
            50,
            "<< /Type /StructTreeRoot /K 51 0 R /ParentTree << /Nums [0 [51 0 R] 1 52 0 R] >> >>",
        ),
        (51, "<< /S /Document /P 50 0 R /Pg 4 0 R /K [52 0 R] >>"),
        (
            52,
            "<< /S /Form /P 51 0 R /K << /Type /OBJR /Obj 10 0 R >> >>",
        ),
    ])
}

/// A page whose fields keep their names has further widgets of those that there are, whichever
/// template they are on, and of those that are made of the template's where there are none. What
/// can have no other widget, and what is of another kind than the field of its name, is under a
/// name of its own.
#[test]
fn a_page_has_more_widgets_of_the_fields_there_are() {
    let mut editor = of_two_templates();
    let of_the_form = ["name", "pay", "g.sum", "sign", "one", "go"];
    assert_eq!(names(&editor), of_the_form);
    let pages = [vec![kept(4, "K"), kept(6, "L")], vec![kept(4, "K")]];
    let made = editor.make_pages(&pages, &mut [], &mut { usize::MAX });
    let laid = |prefix: &str, moved: &str| {
        Ok(MadeTemplate {
            prefix: prefix.to_owned(),
            scripts: 0,
            moved: vec![moved.to_owned()],
        })
    };
    let page = |number, templates| MadePage {
        page: Some(at(number)),
        templates,
    };
    let first = vec![laid("P2.K_0.", "sign"), laid("P2.L_1.", "pay")];
    let second = vec![laid("P3.K_0.", "sign")];
    assert_eq!(made.pages, [page(105, first), page(121, second)]);

    for (number, expected) in [
        // Each that was its own widget is apart from that, for the structure too.
        (
            4,
            "<</Type /Template/MediaBox [0 0 90 90]/StructParents 0\
             /Annots [100 0 R 11 0 R 12 0 R 101 0 R 23 0 R 25 0 R 102 0 R]>>",
        ),
        (
            100,
            "<</Type /Annot/Subtype /Widget/P 4 0 R/Rect [0 0 40 10]/StructParent 1/Parent 10 0 R>>",
        ),
        (52, "<</S /Form/P 51 0 R/K [<</Type /OBJR/Obj 100 0 R>>]>>"),
        (
            10,
            "<</T (name)/FT /Tx/V (Ada)/Kids [100 0 R 106 0 R 114 0 R 122 0 R]>>",
        ),
        // What each button stands for is said for the new ones too.
        (
            20,
            "<</T (pay)/FT /Btn/Ff 49152/V /b\
             /Opt [(cash) (card) (none) (cash) (card) (cash) (card)]\
             /Kids [11 0 R 12 0 R 13 0 R 107 0 R 108 0 R 123 0 R 124 0 R]>>",
        ),
        (24, "<</T (one)/Kids [25 0 R 111 0 R 127 0 R]>>"),
        (
            105,
            "<</Type /Page/MediaBox [0 0 90 90]/TemplateInstantiated /K\
             /Annots [106 0 R 107 0 R 108 0 R 109 0 R 110 0 R 111 0 R 112 0 R \
             114 0 R 115 0 R 116 0 R]>>",
        ),
        (
            106,
            "<</Type /Annot/Subtype /Widget/P 105 0 R/Rect [0 0 40 10]/Parent 10 0 R>>",
        ),
        // A page hides what is on it; a field is one wherever it is.
        (
            112,
            "<</Subtype /Widget/P 105 0 R/Rect [50 40 90 50]\
             /A <</S /Hide/T [106 0 R (P2.K_0.sign)]\
             /Next <</S /ResetForm/Fields [10 0 R 22 0 R (P2.K_0.sign)]>>>>/Parent 26 0 R>>",
        ),
        // One that is made of a template's says what that has from those above it, and is
        // calculated in its turn.
        (
            117,
            "<</T (more)/FT /Tx/V (own)/Q 1/Parent 118 0 R/Kids [116 0 R]>>",
        ),
        (118, "<</T (new)/Kids [117 0 R]>>"),
        (
            5,
            "<</Fields [10 0 R 20 0 R 21 0 R 23 0 R 24 0 R 26 0 R 103 0 R 118 0 R 119 0 R]\
             /CO [22 0 R 32 0 R 117 0 R]/DA (/Helv 10 Tf 0 g)\
             /DR <</Font <</Helv 8 0 R>>>>>>",
        ),
        (103, "<</T (P2)/Kids [104 0 R 113 0 R]>>"),
        (104, "<</T (K_0)/Kids [110 0 R]/Parent 103 0 R>>"),
        (
            110,
            "<</Subtype /Widget/P 105 0 R/Rect [0 60 40 70]/T (sign)/FT /Sig/Parent 104 0 R>>",
        ),
        (113, "<</T (L_1)/Kids [115 0 R]/Parent 103 0 R>>"),
    ] {
        assert_eq!(written(&editor, number), expected, "{number}");
    }
    let expected = [
        "name",
        "pay",
        "g.sum",
        "sign",
        "one",
        "one",
        "one",
        "go",
        "P2.K_0.sign",
        "P2.L_1.pay",
        "new.more",
        "P3.K_0.sign",
    ];
    assert_eq!(names(&editor), expected);

    // What was drawn for the value of another field is drawn for this one's, as its own
    // widget has it.
    let look = shows(&editor, 114).expect("a look");
    assert!(
        look.contains("/Helv 7.00 Tf\n1 g\n") && look.contains("(Ada) Tj"),
        "{look}"
    );
    assert_eq!(shows(&editor, 106), None);
    assert_eq!(named(&editor, "new.more").value.as_text(), "own");

    assert_eq!(editor.fill_field("name", "Grace"), Ok(Vec::new()));
    for widget in [100, 106, 114, 122] {
        let look = shows(&editor, widget).expect("a look");
        assert!(look.contains("(Grace) Tj"), "{widget}: {look}");
    }
    assert!(editor.select_radio("pay", "a"));
    for (widgets, state) in [
        (&[11, 107, 123][..], "/AS /a"),
        (&[12, 13, 108, 124], "/AS /Off"),
    ] {
        for widget in widgets {
            let widget = written(&editor, *widget);
            assert!(widget.contains(state), "{widget}");
        }
    }
    holds(&editor);
}

/// Each template of a page has its place there in what its fields are under (Annex J), whether
/// those before it are on the page or not. One is not where its fields would be under one that
/// can have none, and a page that is left with none is no page.
#[test]
fn a_template_that_cannot_be_laid_is_left_out() {
    let mut editor = editor(&[
        (
            1,
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [10 0 R 12 0 R 13 0 R] >> >>",
        ),
        (
            2,
            "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 90 90] >>",
        ),
        (3, "<< /Type /Page /Parent 2 0 R >>"),
        (
            4,
            "<< /Type /Template /MediaBox [0 0 90 90] /Annots [10 0 R 10 0 R 11 0 R 99 0 R] >>",
        ),
        (5, "<< /Type /Template /MediaBox [0 0 90 90] >>"),
        (
            10,
            "<< /Type /Annot /Subtype /Widget /T (a) /FT /Tx /Rect [0 0 40 10] >>",
        ),
        // One that is above itself.
        (
            11,
            "<< /Type /Annot /Subtype /Widget /T (b) /FT /Tx /Rect [0 0 40 10] /Parent 11 0 R >>",
        ),
        (12, "<< /T (P2) /FT /Tx >>"),
        (13, "<< /T (P3) /Kids [14 0 R] >>"),
        (14, "<< /T (T_1) /FT /Tx /Parent 13 0 R >>"),
    ]);
    let template = |name| renamed(4, name);
    let pages = [
        vec![template("T")],
        vec![renamed(5, "T")],
        vec![template("T"), template("T"), template("T")],
        vec![renamed(99, "T"), template("T")],
        vec![template("")],
        vec![template("a..b"), kept(4, "T")],
    ];
    let made = editor.make_pages(&pages, &mut [], &mut { usize::MAX });
    let prefixes = |page: &MadePage| {
        let templates = page.templates.iter();
        let prefixes = templates.map(|template| match template {
            Ok(made) => made.prefix.clone(),
            Err(Unlaid::NameTaken { field }) => format!("{field} is there"),
            Err(why) => format!("{why:?}"),
        });
        (page.page.is_some(), prefixes.collect::<Vec<String>>())
    };
    let made: Vec<_> = made.pages.iter().map(prefixes).collect();
    let expected = [
        (false, &["P2 is there"][..]),
        (true, &[""]),
        (true, &["P3.T_0.", "P3.T_2.", "P3.T_3."]),
        (true, &["NoPage", "P4.T_1."]),
        (true, &["P5._0."]),
        (true, &["P6.a.b_0.", ""]),
    ];
    let expected = expected.map(|(is_there, all)| {
        let all = all.iter().map(|prefix| (*prefix).to_owned());
        (is_there, all.collect::<Vec<String>>())
    });
    assert_eq!(made, expected);
    assert_eq!(editor.page_count(), 6);
    // What a page lists twice it has once more there, and twice.
    let page = editor.page_refs().pop().expect("the last");
    let (_, page) = editor.dictionary_at(page).expect("a page");
    let listed = Resolve::resolve_key(&editor, &page, editor.intern(b"Annots"));
    let listed = listed.as_array().unwrap_or_default();
    let listed: Vec<Option<ObjRef>> = listed.iter().map(Object::as_objref).collect();
    assert_eq!((listed.len(), listed[0]), (8, listed[1]));
    assert_eq!((listed[3], listed[7]), (Some(at(99)), Some(at(99))));
    let names = names(&editor);
    assert_eq!(names[..4], ["a", "P2", "P3.T_1", "P3.T_0.a"]);
    assert!(names.contains(&"P6.a.b_0.b".to_owned()), "{names:?}");
    // The one that the form does not have is there once it is on a page.
    assert_eq!(named(&editor, "b").widgets.len(), 1);
    assert_eq!(named(&editor, "a").widgets.len(), 2);
    holds(&editor);
}

/// A template of no page of its own is one that is not there: nothing is changed for it.
#[test]
fn no_page_changes_nothing() {
    let mut editor = of_two_templates();
    let none = editor.make_pages(&[], &mut [], &mut { usize::MAX });
    assert_eq!(none, MadePages::default());
    let nowhere = LaidTemplate {
        template: None,
        ..renamed(4, "K")
    };
    let pages = [vec![], vec![renamed(99, "T"), nowhere]];
    let made = editor.make_pages(&pages, &mut [], &mut { usize::MAX });
    let none = |templates| MadePage {
        page: None,
        templates,
    };
    let no_page = vec![Err(Unlaid::NoPage); 2];
    assert_eq!(made.pages, [none(Vec::new()), none(no_page)]);
    assert!(!editor.is_dirty());
}

/// What pages are made of comes to no more than there is room for. With less than they all
/// take the first are there, and each that is not says why; and none is there without any.
#[test]
fn pages_are_made_as_far_as_there_is_room() {
    let pages = [
        vec![renamed(4, "K"), kept(6, "L")],
        vec![kept(4, "K")],
        vec![renamed(6, "L"), renamed(6, "L")],
    ];
    let laid = |room: usize| {
        let mut editor = of_two_templates();
        let mut left = room;
        let made = editor.make_pages(&pages, &mut [], &mut left).pages;
        assert!(left <= room);
        let there = made.iter().filter_map(|page| page.page).collect::<Vec<_>>();
        assert_eq!(editor.page_refs()[1..], there, "{room}");
        assert_eq!(editor.is_dirty(), room > 0 && !there.is_empty(), "{room}");
        let templates = made.iter().flat_map(|page| &page.templates);
        let templates = templates.map(|template| match template {
            Ok(_) => true,
            Err(why) => {
                assert_eq!(*why, Unlaid::TooMuch, "{room}");
                false
            }
        });
        let templates: Vec<bool> = templates.collect();
        assert_eq!(templates.len(), 5);
        // What finds none has none left for what comes after it.
        let laid = templates.iter().take_while(|laid| **laid).count();
        assert!(
            templates[laid..].iter().all(|laid| !laid),
            "{room}: {templates:?}"
        );
        laid
    };
    assert_eq!(laid(0), 0);
    let (mut some, mut all) = (0, 1 << 20);
    assert_eq!(laid(all), 5);
    let mut met = std::collections::BTreeSet::new();
    while some + 1 < all {
        let room = some + (all - some) / 2;
        let laid = laid(room);
        met.insert(laid);
        match laid {
            5 => all = room,
            _ => some = room,
        }
    }
    assert!(
        met.contains(&4) && met.iter().any(|laid| (1..4).contains(laid)),
        "{met:?}"
    );
}

/// An annotation is one by whatever numbers it is named, and so is a field: a page has one of its
/// own of each, which it names by the number of that.
#[test]
fn what_is_named_by_several_numbers_is_one() {
    let mut editor = editor(&[
        (
            1,
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [12 0 R] >> \
             /Names << /Templates << /Names [(K) 4 0 R] >> >> >>",
        ),
        (
            2,
            "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 90 90] >>",
        ),
        (3, "<< /Type /Page /Parent 2 0 R >>"),
        (
            4,
            "<< /Type /Template /MediaBox [0 0 90 90] \
             /Annots [20 0 R 21 0 R 10 0 R 11 0 R 23 0 R 24 0 R] >>",
        ),
        (
            10,
            "<< /Subtype /Widget /P 23 0 R /Rect [0 0 40 10] /Parent 22 0 R >>",
        ),
        (
            11,
            "<< /Subtype /Widget /P 4 0 R /Rect [0 20 40 30] /Parent 12 0 R >>",
        ),
        (12, "<< /T (a) /FT /Tx /Kids [21 0 R 11 0 R 20 0 R] >>"),
        (20, "10 0 R"),
        (21, "20 0 R"),
        (22, "12 0 R"),
        // The template itself, and what goes round, is no annotation.
        (23, "4 0 R"),
        (24, "24 0 R"),
    ]);
    let made = editor.spawn_page(b"K", 1).expect("a page");
    assert_eq!((made.page, &*made.prefix), (at(102), "P2.K_0."));
    for (number, expected) in [
        (
            102,
            "<</Type /Page/MediaBox [0 0 90 90]/TemplateInstantiated /K\
             /Annots [103 0 R 103 0 R 103 0 R 104 0 R 102 0 R 24 0 R]>>",
        ),
        (
            103,
            "<</Subtype /Widget/P 102 0 R/Rect [0 0 40 10]/Parent 105 0 R>>",
        ),
        (
            104,
            "<</Subtype /Widget/P 102 0 R/Rect [0 20 40 30]/Parent 105 0 R>>",
        ),
        (
            105,
            "<</T (a)/FT /Tx/Kids [103 0 R 104 0 R]/Parent 101 0 R>>",
        ),
    ] {
        assert_eq!(written(&editor, number), expected, "{number}");
    }
    assert_eq!(names(&editor), ["a", "P2.K_0.a"]);
}

/// What a button of a template hides that is not on the template is what the page's hides too,
/// and what its action lists is listed for the page, with the page's own for the template's.
#[test]
fn a_button_hides_what_is_on_another_page() {
    let mut editor = editor(&[
        (
            1,
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [6 0 R 7 0 R] >> \
             /Names << /Templates << /Names [(K) 4 0 R] >> >> >>",
        ),
        (
            2,
            "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 90 90] >>",
        ),
        (3, "<< /Type /Page /Parent 2 0 R /Annots [6 0 R] >>"),
        (
            4,
            "<< /Type /Template /MediaBox [0 0 90 90] /Annots [7 0 R] >>",
        ),
        (
            6,
            "<< /Subtype /Widget /P 3 0 R /Rect [0 0 40 10] /T (note) /FT /Tx >>",
        ),
        (
            7,
            "<< /Subtype /Widget /P 4 0 R /Rect [0 0 40 10] /T (go) /FT /Btn /Ff 65536 \
             /A << /S /Hide /T 6 0 R /Next [<< /S /Hide /T 7 0 R /H false >> \
             << /S /Hide /T 8 0 R >> << /S /ResetForm /Fields 8 0 R >>] >> >>",
        ),
        (8, "[6 0 R 7 0 R]"),
    ]);
    let made = editor.spawn_page(b"K", 1).expect("a page");
    assert_eq!((made.page, &*made.prefix), (at(102), "P2.K_0."));
    assert_eq!(
        written(&editor, 103),
        "<</Subtype /Widget/P 102 0 R/Rect [0 0 40 10]/T (go)/FT /Btn/Ff 65536\
         /A <</S /Hide/T 6 0 R/Next [<</S /Hide/T 103 0 R/H false>> \
         <</S /Hide/T 104 0 R>> <</S /ResetForm/Fields 104 0 R>>]>>/Parent 101 0 R>>"
    );
    assert_eq!(written(&editor, 104), "[6 0 R 103 0 R]");
    let numbers = editor.object_numbers();
    assert_eq!(numbers.last(), Some(&104));
}

/// The fields that are made of those of a template are in the order that their widgets have on
/// it, in the form and by their numbers, and no other each time.
#[test]
fn new_fields_are_in_the_order_of_their_widgets() {
    let order = [17, 12, 15, 10, 13, 16, 11, 14];
    let widget = |number: &u32| {
        let field = format!("/T (f{number}) /FT /Tx /Rect [0 0 9 9]");
        let widget = format!("<< /Subtype /Widget /P 4 0 R {field} >>");
        (*number, widget)
    };
    let widgets: Vec<(u32, String)> = order.iter().map(widget).collect();
    let listed: String = order
        .iter()
        .map(|widget| format!("{widget} 0 R "))
        .collect();
    let template = format!("<< /Type /Template /MediaBox [0 0 90 90] /Annots [{listed}] >>");
    let mut objects = vec![
        (1, "<< /Type /Catalog /Pages 2 0 R /AcroForm 5 0 R >>"),
        (
            2,
            "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 90 90] >>",
        ),
        (3, "<< /Type /Page /Parent 2 0 R >>"),
        (4, template.as_str()),
        (5, "<< /Fields [] >>"),
    ];
    let widgets = widgets.iter();
    objects.extend(widgets.map(|(number, widget)| (*number, widget.as_str())));
    let mut editor = editor(&objects);
    let made = editor.make_pages(&[vec![kept(4, "K")]], &mut [], &mut { usize::MAX });
    assert!(made.pages[0].page.is_some(), "{made:?}");
    assert_eq!(names(&editor), order.map(|number| format!("f{number}")));
    assert_eq!(
        written(&editor, 5),
        "<</Fields [109 0 R 110 0 R 111 0 R 112 0 R 113 0 R 114 0 R 115 0 R 116 0 R]>>"
    );
    holds(&editor);
}

/// What each field takes from those above it on the template it says itself on a page, for any
/// number of them what one above them says once: as far as there is room for all that.
#[test]
fn what_is_taken_from_above_is_paid_for_by_each_field() {
    let above = format!(
        "<< /FT /Tx /Q 1 /DA ({}) /Kids [11 0 R 12 0 R 13 0 R] >>",
        "g ".repeat(99)
    );
    let field = |name| format!("<< /Parent 10 0 R /T ({name}) /Subtype /Widget /Q 0 >>");
    let fields = ["a", "b", "c"].map(field);
    let editor = editor(&[
        (1, "<< /Type /Catalog /Pages 2 0 R >>"),
        (2, "<< /Type /Pages /Kids [] /Count 0 >>"),
        (4, "<< /Type /Template /Annots [11 0 R 12 0 R 13 0 R] >>"),
        (10, &above),
        (11, &fields[0]),
        (12, &fields[1]),
        (13, &fields[2]),
    ]);
    let kind = Kind {
        from: 0,
        template: at(4),
        is_renamed: true,
        is_first: true,
    };
    let said = |room: usize| {
        let mut making = Making::of(&editor, &mut [], usize::MAX);
        making.titles = room;
        let version = editor.text_version();
        let template = editor.read_template(kind, version, &mut making);
        let template = template.expect("a template");
        let warnings = editor.document().warnings();
        let is_told = warnings
            .iter()
            .any(|warning| warning.kind == WarningKind::FieldTreeTruncated);
        assert_eq!(is_told, making.titles == 0);
        let own = template.own.iter().filter_map(|own| own.object.as_dict());
        let says = |key: &'static [u8]| {
            let key = editor.intern(key);
            own.clone().filter(|own| own.contains_key(key)).count()
        };
        assert_eq!(says(b"Parent"), 0);
        let own = own
            .clone()
            .filter_map(|own| own.get_int(editor.intern(b"Q")));
        assert_eq!(own.collect::<Vec<_>>(), [0; 3]);
        (says(b"FT"), says(b"DA"))
    };
    assert_eq!(said(1 << 20), (3, 3));
    assert_eq!(said(500), (3, 2));
}

/// Each widget that shows the value of a field that there is pays for what is read of that: its
/// text, and of a list box all that there is to choose from, by which it is as large as it is.
#[test]
fn a_value_is_paid_for_by_each_widget_that_is_to_show_it() {
    let long = "m".repeat(20_000);
    let options = "(one of them) ".repeat(2_000);
    let list = format!("/FT /Ch /V (one of them) /Opt [{options}]");
    let text = format!("/FT /Tx /V ({long})");
    for field in [&list, &text] {
        let field = format!("<< {field} /T (a) /Rect [0 0 90 90] /Subtype /Widget /P 3 0 R >>");
        let kind = &field[3..10];
        let same = format!("<< {kind} /T (a) /Rect [0 0 90 90] /Subtype /Widget /P 4 0 R >>");
        let mut editor = editor(&[
            (
                1,
                "<< /Type /Catalog /Pages 2 0 R /Names << /Templates 5 0 R >> /AcroForm \
                 << /Fields [6 0 R] /DA (/Helv 0 Tf) >> >>",
            ),
            (
                2,
                "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 90 90] >>",
            ),
            (3, "<< /Type /Page /Parent 2 0 R /Annots [6 0 R] >>"),
            (
                4,
                "<< /Type /Template /MediaBox [0 0 90 90] /Annots [7 0 R] >>",
            ),
            (5, "<< /Names [(K) 4 0 R] >>"),
            (6, &field),
            (7, &same),
        ]);
        let pages = vec![vec![kept(4, "K")]; 50];
        let made = editor.make_pages(&pages, &mut [], &mut { 200_000 });
        let there = made.pages.iter().filter(|page| page.page.is_some());
        let there = there.count();
        assert!((1..=10).contains(&there), "{there}");
        assert_eq!(named(&editor, "a").widgets.len(), there + 1);
        holds(&editor);
    }
}

/// A page is a look as it is shown: what is within its crop box, turned as it is and in points,
/// with what the nodes above it hand it.
#[test]
fn a_page_is_a_look_as_it_is_shown() {
    let mut editor = editor(&[
        (1, "<< /Type /Catalog /Pages 2 0 R >>"),
        (
            2,
            "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /MediaBox [0 0 90 80] /Rotate 90 \
             /Resources << /XObject << /Fm 6 0 R >> >> >>",
        ),
        (
            3,
            "<< /Type /Page /Parent 2 0 R /CropBox [10 20 100 60] /UserUnit 2 \
             /Group << /S /Transparency >> /Contents [5 0 R 7 0 R] >>",
        ),
        (
            4,
            "<< /Type /Page /Parent 2 0 R /Rotate 0 /Resources << >> >>",
        ),
        (5, "<< /Length 8 >>\nstream\nq /Fm Do\nendstream"),
        (
            6,
            "<< /Type /XObject /Subtype /Form /BBox [0 0 9 9] /Length 1 >>\nstream\nn\nendstream",
        ),
        (7, "<< /Length 3 >>\nstream\nQ Q\nendstream"),
    ]);
    let mut room = 1 << 20;
    let look = editor.page_as_a_look(at(3), None, &mut room);
    let look = look.expect("a look");
    assert_eq!(
        written(&editor, look.num),
        "<</Type /XObject/Subtype /Form/BBox [10 20 90 60]/Matrix [0 -2 2 0 -40 180]\
         /Resources <</XObject <</Fm 6 0 R>>>>/Group <</S /Transparency>>>>"
    );
    let content = editor.stream_bytes(look).expect("content");
    // A state that the page restores and has not saved is none of what the look is drawn on.
    assert_eq!(content, b"q /Fm Do\nQ  \n");
    let used = (1 << 20) - room;
    assert!((1..4096).contains(&used), "{used}");

    // One that draws nothing is a look that shows nothing.
    let blank = editor.page_as_a_look(at(4), None, &mut room);
    let blank = blank.expect("a look");
    assert_eq!(
        written(&editor, blank.num),
        "<</Type /XObject/Subtype /Form/BBox [0 0 90 80]/Matrix [1 0 0 1 0 0]/Resources <<>>>>"
    );
    assert_eq!(editor.stream_bytes(blank), Some(Vec::new()));

    // With too little there is none, and no room for another after it.
    let mut room = used - 1;
    assert_eq!(editor.page_as_a_look(at(3), None, &mut room), None);
    assert_eq!(room, 0);
    let mut room = used;
    assert!(editor.page_as_a_look(at(3), None, &mut room).is_some());
    assert_eq!(room, 0);
    assert_eq!(editor.page_as_a_look(at(4), None, &mut room), None);
    assert_eq!(editor.page_as_a_look(at(99), None, &mut (1 << 20)), None);
    holds(&editor);
}
