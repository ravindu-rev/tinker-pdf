//! Page templates (12.7.7): the pages a document has under a name, and the pages that are
//! made of them (`docs/features/forms.md`, *Page templates*).

mod render_support;
mod written_support;

use render_support::{raw_pdf, raw_stream};
use tinker_pdf::{
    Action, DefectKind, Destination, Document, DocumentEditor, Field, ObjRef, Object, Page,
    PageTemplate, PdfString, RenderOptions, SpawnError, WriteMode, WriteOptions,
};
use written_support::{expecting, rewritten, Expected};

fn template(name: &[u8], num: u32, page: Option<u32>) -> PageTemplate {
    PageTemplate {
        name: name.to_vec(),
        reference: ObjRef { num, gen: 0 },
        page,
    }
}

/// A document of two pages, whose names dictionary says `names`, with a page that is in no
/// page tree as its object 5, and `objects` after that.
fn named(names: &str, objects: &[&str]) -> Document {
    let mut all = vec![
        format!("<< /Type /Catalog /Pages 2 0 R {names} >>"),
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /MediaBox [0 0 200 200] >>".to_string(),
        "<< /Type /Page /Parent 2 0 R >>".to_string(),
        "<< /Type /Page /Parent 2 0 R >>".to_string(),
        "<< /Type /Template /MediaBox [0 0 200 200] >>".to_string(),
    ];
    all.extend(objects.iter().map(|object| object.to_string()));
    let all: Vec<Vec<u8>> = all.into_iter().map(String::into_bytes).collect();
    Document::open(raw_pdf(&all)).expect("it opens")
}

/// The templates that a document shows are listed before those it does not, each tree by
/// its names, and each says which page it is or that it is on none.
#[test]
fn templates_are_listed() {
    let document = named(
        "/Names << /Pages << /Names [(ORDER) 4 0 R] >> /Templates 6 0 R >>",
        &[
            "<< /Kids [7 0 R 8 0 R] >>",
            "<< /Limits [(BLANK) (LISTED)] /Names [(BLANK) 10 0 R (LISTED) 3 0 R] >>",
            "<< /Limits [(NONE) <FEFF00FC>] /Names [(NONE) 7 (NULL) 99 0 R (TREE) [5 0 R] \
             <FEFF00FC> 9 0 R] >>",
            "<< /Type /Template /MediaBox [0 0 100 100] >>",
            // 7.3.10: a reference to a reference.
            "5 0 R",
        ],
    );
    let expected = [
        template(b"ORDER", 4, Some(1)),
        template(b"BLANK", 5, None),
        // Under the name of one that is hidden, and shown.
        template(b"LISTED", 3, Some(0)),
        template(b"\xfe\xff\x00\xfc", 9, None),
    ];
    let templates = document.page_templates();
    assert_eq!(templates, expected);
    let hidden: Vec<bool> = templates.iter().map(PageTemplate::is_hidden).collect();
    assert_eq!(hidden, [false, true, false, true]);
    assert_eq!(document.editor().page_templates(), expected);
    // One that is hidden is no page of the document.
    assert_eq!(document.page_count(), 2);
    assert!(document.warnings().is_empty(), "{:?}", document.warnings());

    for names in [
        "",
        "/Names 7",
        "/Names << /Pages 3 0 R >>",
        "/Names << /Templates [5 0 R] >>",
    ] {
        assert!(named(names, &[]).page_templates().is_empty(), "{names}");
    }
}

/// What an editor has made of the pages is what its templates are told by.
#[test]
fn templates_are_of_the_document_as_it_is_edited() {
    let document = named(
        "/Names << /Pages << /Names [(ONE) 3 0 R (TWO) 4 0 R] >> >>",
        &[],
    );
    let mut editor = document.editor();
    assert!(editor.move_page(0, 1));
    let expected = [template(b"ONE", 3, Some(1)), template(b"TWO", 4, Some(0))];
    assert_eq!(editor.page_templates(), expected);
}

const MODES: [WriteMode; 2] = [WriteMode::Incremental, WriteMode::Rewrite];

fn save(editor: &DocumentEditor, mode: WriteMode) -> Vec<u8> {
    editor.save(&WriteOptions {
        mode,
        ..WriteOptions::default()
    })
}

/// A document whose second page is a template that is shown, `TERMS`, and that has a hidden
/// one, `REPEAT`, with a form on it: fields of each kind, one of two widgets, two under one
/// that is none to fill in, one that is calculated of others, and a button that resets some
/// of them; and a note with its pop-up window and a link to the page itself. With `shown`
/// the hidden one is the third page instead.
fn order_form(shown: bool) -> Vec<u8> {
    let (kids, repeat) = match shown {
        true => ("[3 0 R 4 0 R 6 0 R] /Count 3", "/Type /Page /Parent 2 0 R"),
        false => ("[3 0 R 4 0 R] /Count 2", "/Type /Template"),
    };
    let hidden = match shown {
        true => "/Pages << /Names [(REPEAT) 6 0 R (TERMS) 4 0 R] >>",
        false => "/Pages << /Names [(TERMS) 4 0 R] >> /Templates << /Names [(REPEAT) 6 0 R] >>",
    };
    let widget = "/Type /Annot /Subtype /Widget /P 6 0 R /F 4";
    let dictionaries = [
        format!("<< /Type /Catalog /Pages 2 0 R /Names << {hidden} >> /AcroForm 5 0 R >>"),
        format!(
            "<< /Type /Pages /Kids {kids} /MediaBox [0 0 200 200] /Rotate 90 \
             /Resources << /Font << /F1 7 0 R >> >> >>"
        ),
        "<< /Type /Page /Parent 2 0 R /Contents 8 0 R >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /Contents 9 0 R >>".to_string(),
        "<< /Fields [10 0 R 11 0 R 14 0 R 17 0 R 18 0 R] /CO [16 0 R] /DA (/F1 10 Tf 0 g) \
         /DR << /Font << /F1 7 0 R >> >> >>"
            .to_string(),
        format!(
            "<< {repeat} /MediaBox [0 0 200 200] /Rotate 0 /Contents 9 0 R \
             /Resources << /Font << /F1 7 0 R >> >> /Annots [10 0 R 12 0 R 13 0 R 15 0 R \
             16 0 R 17 0 R 18 0 R 19 0 R 20 0 R 21 0 R] >>"
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
            .to_string(),
    ];
    let mut all: Vec<Vec<u8>> = dictionaries.into_iter().map(String::into_bytes).collect();
    let content = |text: &str| raw_stream("", text.as_bytes());
    all.push(content("BT /F1 12 Tf 20 100 Td (A page) Tj ET"));
    all.push(content(
        "1 0 0 RG 5 5 190 190 re S BT /F1 12 Tf 20 180 Td (An order) Tj ET",
    ));
    let form = |text: &str| {
        let entries = "/Type /XObject /Subtype /Form /BBox [0 0 100 14] \
                       /Resources << /Font << /F1 7 0 R >> >>";
        raw_stream(entries, text.as_bytes())
    };
    let widgets = [
        format!(
            "<< {widget} /FT /Tx /T (name) /V (Ada) /Rect [20 150 120 164] \
             /AP << /N 22 0 R >> >>"
        ),
        "<< /FT /Tx /T (item) /V (3) /Kids [12 0 R 13 0 R] >>".to_string(),
        format!("<< {widget} /Parent 11 0 R /Rect [20 130 60 144] >>"),
        format!("<< {widget} /Parent 11 0 R /Rect [80 130 120 144] >>"),
        "<< /T (line) /FT /Tx /Kids [15 0 R 16 0 R] >>".to_string(),
        format!("<< {widget} /Parent 14 0 R /T (price) /V (2) /Rect [20 110 60 124] >>"),
        format!(
            "<< {widget} /Parent 14 0 R /T (total) /Rect [80 110 120 124] /AA << /C << \
             /S /JavaScript /JS (AFSimple_Calculate\\(\"PRD\", new Array\\(\"item\", \
             \"line.price\"\\)\\);) >> >> >>"
        ),
        format!(
            "<< {widget} /FT /Btn /T (paid) /V /Off /AS /Off /Rect [20 90 34 104] \
             /AP << /N << /Yes 23 0 R /Off 24 0 R >> >> >>"
        ),
        format!(
            "<< {widget} /FT /Btn /Ff 65536 /T (clear) /Rect [80 90 120 104] \
             /A << /S /ResetForm /Fields [(name) (line.price)] >> >>"
        ),
        "<< /Type /Annot /Subtype /Link /Rect [20 60 60 74] /P 6 0 R \
         /A << /S /GoTo /D [6 0 R /Fit] >> >>"
            .to_string(),
        "<< /Type /Annot /Subtype /Text /Rect [80 60 100 80] /P 6 0 R /Contents (Ask) \
         /Popup 21 0 R >>"
            .to_string(),
        "<< /Type /Annot /Subtype /Popup /Rect [100 20 190 60] /P 6 0 R /Parent 20 0 R >>"
            .to_string(),
    ];
    all.extend(widgets.into_iter().map(String::into_bytes));
    all.push(form("BT /F1 10 Tf 0 g 2 4 Td (Ada) Tj ET"));
    all.push(form("0 0 14 14 re f"));
    all.push(form("0 0 1 RG 0.5 0.5 13 13 re S"));
    raw_pdf(&all)
}

/// What the raw file lacks and nothing else.
const RAW: [Expected; 1] = [Expected::Defect(DefectKind::BinaryCommentMissing)];

fn values(fields: &[Field]) -> Vec<(String, String)> {
    let fields = fields.iter();
    fields
        .map(|field| (field.name.clone(), field.value.as_text()))
        .collect()
}

/// `text` as what an entry has.
fn string(text: &str) -> Object {
    Object::String(PdfString::literal(text.as_bytes().to_vec()))
}

/// The number of the object that the entry at `path` names.
fn number(editor: &DocumentEditor, path: &str) -> u32 {
    let entry = editor.entry_at(path).expect("it has one");
    entry.as_objref().expect("it names an object").num
}

fn drawn(document: &Document, index: u32) -> Vec<u8> {
    let page = document.page(index).expect("a page");
    page.render(&RenderOptions::default()).data
}

/// A template that is made two pages of has its fields three times, each time under other
/// names, by the scheme that 12.7.8.3.3 has for them, and what is filled into one is in no
/// other.
#[test]
fn spawned_fields_are_named_and_fill_independently() {
    let input = order_form(false);
    let read = expecting("the form", input.clone(), &RAW);
    let of_the_template = values(&read.form_fields());
    assert_eq!(of_the_template.len(), 6);
    for mode in MODES {
        let document = Document::open(input.clone()).expect("it opens");
        let mut editor = document.editor();
        // The later one goes before the one that is the third page by then.
        let first = editor.spawn_page(b"REPEAT", 2).expect("it is made");
        let second = editor.spawn_page(b"REPEAT", 2).expect("it is made");
        assert_eq!((first.prefix.as_str(), first.scripts), ("P3.REPEAT_0.", 1));
        assert_eq!(
            (second.prefix.as_str(), second.scripts),
            ("P3.REPEAT_1.", 1)
        );
        assert_eq!(editor.page_refs()[2..], [second.page, first.page]);

        // Each has what the template's has until it is filled in.
        let mut expected = of_the_template.clone();
        for prefix in [&first.prefix, &second.prefix] {
            let of_it = of_the_template.iter();
            expected.extend(of_it.map(|(name, value)| (format!("{prefix}{name}"), value.clone())));
        }
        assert_eq!(values(&editor.fields()), expected);

        let given = [
            (&first.prefix, "name", "Grace"),
            (&first.prefix, "item", "4"),
            (&second.prefix, "name", "Edsger"),
            (&second.prefix, "line.price", "7"),
        ];
        for (prefix, field, value) in given {
            let name = format!("{prefix}{field}");
            assert_eq!(editor.fill_field(&name, value), Ok(Vec::new()), "{name}");
            let field = expected.iter_mut().find(|(field, _)| *field == name);
            field.expect("it is one of them").1 = value.to_string();
        }
        let paid = format!("{}paid", first.prefix);
        assert!(editor.set_checkbox(&paid, true));
        let field = expected.iter_mut().find(|(field, _)| *field == paid);
        field.expect("it is one of them").1 = "Yes".to_string();

        let saved = rewritten("a form of three", &input, save(&editor, mode));
        assert_eq!(values(&saved.form_fields()), expected, "{mode:?}");
        // The template is what it was, and so are the pages there were.
        assert_eq!(saved.page_templates().len(), 2);
        let editor = saved.editor();
        let template = "/Root/Names/Templates/Names/1/Annots/0";
        let shown = |path: &str| number(&editor, &format!("{path}/AP/N"));
        assert_eq!(shown(template), 22);
        assert_ne!(shown("/Root/Pages/Kids/2/Annots/0"), 22);
        for index in [0, 1] {
            assert!(
                drawn(&saved, index) == drawn(&read, index),
                "{mode:?} {index}"
            );
        }
        let pages: Vec<Vec<u8>> = (0..4).map(|index| drawn(&saved, index)).collect();
        assert!(pages[2] != pages[3], "{mode:?}");
    }
}

/// A page is drawn as the template would be if it were one, has annotations of its own that
/// go to it and to its fields, and is calculated with what was.
#[test]
fn a_page_is_what_its_template_is() {
    let input = order_form(false);
    let twin = expecting("the form, its template shown", order_form(true), &RAW);
    for mode in MODES {
        let document = Document::open(input.clone()).expect("it opens");
        let mut editor = document.editor();
        let made = editor.spawn_page(b"REPEAT", 2).expect("it is made");
        let terms = editor.spawn_page(b"TERMS", 0).expect("it is made");
        // It has no fields, and so nothing in front of them.
        assert_eq!((terms.prefix.as_str(), terms.scripts), ("", 0));
        let saved = rewritten("two pages of templates", &input, save(&editor, mode));
        assert_eq!(saved.page_count(), 4);
        for (page, of_the_twin) in [(0, 1), (1, 0), (2, 1), (3, 2)] {
            let is_one = drawn(&saved, page) == drawn(&twin, of_the_twin);
            assert!(is_one, "{mode:?}: page {page}");
        }

        let editor = saved.editor();
        for (page, name) in [(0, "TERMS"), (3, "REPEAT")] {
            let entry = |key: &str| editor.entry_at(&format!("/Root/Pages/Kids/{page}/{key}"));
            let is_named = |key: &str, name: &str| {
                let entry = entry(key).expect("it has one").as_name();
                entry == Some(editor.document().intern(name.as_bytes()))
            };
            assert!(is_named("Type", "Page"), "{mode:?}");
            assert!(is_named("TemplateInstantiated", name), "{mode:?}");
        }
        let page = saved.page(3).expect("a page");
        let of_the_twin = twin.page(2).expect("a page");
        let kinds = |page: &Page| {
            let annotations = page.annotations().into_iter();
            annotations.map(|one| one.kind).collect::<Vec<_>>()
        };
        assert_eq!(kinds(&page), kinds(&of_the_twin));
        assert_eq!(page.annotations().len(), 10);
        for annotation in page.annotations() {
            let r = annotation.reference.expect("each is an object");
            assert!(r.num > 24, "{mode:?}: the template's {r:?}");
        }
        let links = page.links();
        let target = links.first().and_then(|link| link.target.as_ref());
        let goes_to = match target {
            Some(Action::GoTo(Destination::Explicit { page_index, .. })) => *page_index,
            _ => None,
        };
        assert_eq!(goes_to, Some(3), "{mode:?}: {target:?}");
        let at = |path: &str| format!("/Root/Pages/Kids/3/Annots/{path}");
        // The window is the note's, and the note the window's.
        let note = number(&editor, &at("8/Popup"));
        assert_eq!(note, number(&editor, "/Root/Pages/Kids/3/Annots/9"));
        let note = number(&editor, &at("9/Parent"));
        assert_eq!(note, number(&editor, "/Root/Pages/Kids/3/Annots/8"));

        for (place, field) in [(0, "name"), (1, "line.price")] {
            let said = editor.entry_at(&at(&format!("6/A/Fields/{place}")));
            let said = said.expect("the button resets it");
            let said = said.as_string().expect("it says its name");
            assert_eq!(said.bytes, format!("{}{field}", made.prefix).into_bytes());
        }
        let fields = saved.form_fields();
        let order = saved.calculation_order();
        let calculated = order.iter().map(|r| {
            let mut fields = fields.iter().filter(|field| field.reference == *r);
            fields.next().expect("it is a field").name.as_str()
        });
        assert_eq!(
            calculated.collect::<Vec<_>>(),
            ["line.total", "P3.REPEAT_0.line.total"],
            "{mode:?}"
        );
    }
}

/// What a template is called parts the names of its fields where it has full stops in it,
/// may be written in two bytes a character, and is given the least number that none has.
#[test]
fn a_page_has_the_name_of_its_template() {
    let widget = "<< /Type /Annot /Subtype /Widget /FT /Tx /T (a) /Rect [0 0 50 20] >>";
    let document = named(
        "/Names << /Templates << /Names [() 6 0 R (A.B) 6 0 R (R) 6 0 R <FEFF00FC> 6 0 R] >> >> \
         /AcroForm << /Fields [7 0 R 8 0 R] >>",
        &[
            "<< /Type /Template /MediaBox [0 0 90 90] /Annots [7 0 R] >>",
            widget,
            "<< /T (P1) /Kids [9 0 R 10 0 R] >>",
            "<< /T (R_0) /Parent 8 0 R /FT /Tx >>",
            "<< /T (R_2) /Parent 8 0 R /FT /Tx >>",
        ],
    );
    let mut editor = document.editor();
    let mut spawned = |name: &[u8]| {
        let page = editor.spawn_page(name, 0).expect("it is made");
        let saved = Document::open(save(&editor, WriteMode::Rewrite)).expect("it opens");
        let said = saved
            .editor()
            .entry_at("/Root/Pages/Kids/0/TemplateInstantiated");
        let said = said.ok();
        let said = said.and_then(|said| said.as_name());
        (
            page.prefix,
            said.and_then(|said| saved.cos().name_bytes(said))
                .map(|said| said.to_vec()),
        )
    };
    let says = |name: &[u8]| Some(name.to_vec());
    assert_eq!(spawned(b"R"), ("P1.R_1.".to_string(), says(b"R")));
    assert_eq!(spawned(b"R"), ("P1.R_3.".to_string(), says(b"R")));
    assert_eq!(spawned(b"A.B"), ("P1.A.B_0.".to_string(), says(b"A.B")));
    assert_eq!(spawned(b"A.B"), ("P1.A.B_1.".to_string(), says(b"A.B")));
    // Neither can be said by a name.
    assert_eq!(spawned(b"\xfe\xff\x00\xfc"), ("P1.ü_0.".to_string(), None));
    assert_eq!(spawned(b""), ("P1._0.".to_string(), None));
    let names: Vec<String> = editor
        .fields()
        .into_iter()
        .map(|field| field.name)
        .collect();
    assert_eq!(
        names,
        [
            "a",
            "P1.R_0",
            "P1.R_2",
            "P1.R_1.a",
            "P1.R_3.a",
            "P1.A.B_0.a",
            "P1.A.B_1.a",
            "P1.ü_0.a",
            "P1._0.a"
        ]
    );
}

/// A field that is signed on the template is one to sign on the page, whose lock is on the
/// page's own fields.
#[test]
fn a_signed_field_is_one_to_sign_on_the_page() {
    let document = named(
        "/Names << /Templates << /Names [(S) 6 0 R] >> >> /AcroForm << /Fields [7 0 R 8 0 R] >>",
        &[
            "<< /Type /Template /MediaBox [0 0 90 90] /Annots [7 0 R 8 0 R] >>",
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (a) /Rect [0 0 50 20] >>",
            "<< /Type /Annot /Subtype /Widget /FT /Sig /T (seal) /V 9 0 R /Rect [0 30 50 50] \
             /AP << /N 10 0 R >> /Lock << /Type /SigFieldLock /Action /Include \
             /Fields [(a) (other)] >> >>",
            "<< /Type /Sig /Filter /Adobe.PPKLite /SubFilter /adbe.pkcs7.detached >>",
            "<< /Type /XObject /Subtype /Form /BBox [0 0 50 20] /Length 0 >>\nstream\n\nendstream",
        ],
    );
    let mut editor = document.editor();
    let page = editor.spawn_page(b"S", 1).expect("it is made");
    assert_eq!(page.prefix, "P2.S_0.");
    let saved = Document::open(save(&editor, WriteMode::Rewrite)).expect("it opens");
    let editor = saved.editor();
    let entry = |path: &str| editor.entry_at(&format!("/Root/Pages/Kids/1/Annots/1/{path}"));
    for gone in ["V", "AP"] {
        assert_eq!(entry(gone).ok(), None, "{gone}");
    }
    let locked = [0, 1].map(|place| {
        let name = entry(&format!("Lock/Fields/{place}")).expect("it locks two");
        String::from_utf8(name.as_string().expect("by name").bytes.clone()).expect("ASCII")
    });
    assert_eq!(locked, ["P2.S_0.a", "other"]);
    // The template's is signed yet.
    assert!(editor.entry_at("/Root/AcroForm/Fields/1/V").is_ok());
}

/// 7.3.10: what a template, its fields and what is on it are named by may be a reference
/// that leads on to another.
#[test]
fn a_template_is_followed_through_references() {
    let document = named(
        "/Names << /Templates << /Names [(R) 9 0 R] >> >> \
         /AcroForm << /Fields [8 0 R] /CO [11 0 R] >>",
        &[
            "<< /Type /Template /MediaBox [0 0 90 90] /Annots [7 0 R 12 0 R] >>",
            "<< /Type /Annot /Subtype /Link /Rect [0 0 9 9] \
             /A << /S /GoTo /D [9 0 R /Fit] >> >>",
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (a) /Rect [0 0 50 20] /P 9 0 R >>",
            "10 0 R",
            "6 0 R",
            "8 0 R",
            "8 0 R",
        ],
    );
    let mut editor = document.editor();
    let made = editor.spawn_page(b"R", 2).expect("it is made");
    let fields: Vec<String> = editor
        .fields()
        .into_iter()
        .map(|field| field.name)
        .collect();
    assert_eq!(fields, ["a", "P3.R_0.a"]);
    let at = |path: &str| number(&editor, path);
    for its_page in ["Annots/0/A/D/0", "Annots/1/P"] {
        assert_eq!(
            at(&format!("/Root/Pages/Kids/2/{its_page}")),
            made.page.num,
            "{its_page}"
        );
    }
    assert_eq!(at("/Root/AcroForm/CO/1"), at("/Root/Pages/Kids/2/Annots/1"));
}

/// A page that cannot be made is refused by name, and nothing is written.
#[test]
fn a_page_that_cannot_be_made_is_refused() {
    let document = Document::open(order_form(false)).expect("it opens");
    let mut editor = document.editor();
    for (name, index, refusal) in [
        (&b"NOTHING"[..], 0, SpawnError::NoSuchTemplate),
        (b"repeat", 0, SpawnError::NoSuchTemplate),
        (b"REPEAT", 3, SpawnError::PastTheEnd { pages: 2 }),
        (b"TERMS", u32::MAX, SpawnError::PastTheEnd { pages: 2 }),
    ] {
        assert_eq!(editor.spawn_page(name, index), Err(refusal));
    }
    assert!(!editor.is_dirty());

    // The page's would be under one that is filled in.
    let named = editor.set_entry("/Root/AcroForm/Fields/0/T", string("P1"));
    named.expect("it has one");
    let changed = editor.changed_numbers();
    let refusal = SpawnError::NameTaken {
        field: "P1".to_string(),
    };
    assert_eq!(editor.spawn_page(b"REPEAT", 0), Err(refusal));
    assert_eq!(editor.changed_numbers(), changed);
    assert_eq!(editor.page_count(), 2);
    let page = editor
        .spawn_page(b"REPEAT", 1)
        .expect("the second page's are not");
    assert_eq!(page.prefix, "P2.REPEAT_0.");
}

/// A template whose fields are above themselves, and whose actions lead back to themselves,
/// is gone through once.
#[test]
fn a_damaged_template_ends() {
    let document = named(
        "/Names << /Templates << /Names [(D) 6 0 R] >> >> /AcroForm 11 0 R",
        &[
            "<< /Type /Template /MediaBox [0 0 90 90] /Annots [7 0 R 7 0 R 99 0 R 6 0 R 3 \
             << /Type /Annot /Subtype /Link /Rect [0 0 9 9] /A 9 0 R >> 8 0 R] >>",
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (a) /Parent 8 0 R /Rect [0 0 50 20] \
             /A 9 0 R >>",
            "<< /T (b) /Parent 7 0 R /Kids [7 0 R 8 0 R] >>",
            "<< /S /ResetForm /Fields 10 0 R /Next [9 0 R << /S /Hide /T 10 0 R /Next 9 0 R >>] >>",
            "[(b.a) 10 0 R 7 0 R]",
            "<< /Fields [8 0 R] /CO [7 0 R 7 0 R] >>",
        ],
    );
    let mut editor = document.editor();
    for _ in 0..3 {
        editor.spawn_page(b"D", 2).expect("it is made");
    }
    for mode in MODES {
        let saved = Document::open(save(&editor, mode)).expect("it opens");
        assert_eq!(saved.page_count(), 5);
        let _ = saved.form_fields();
        assert_eq!(saved.page_templates().len(), 1);
    }
}
