//! The editor reads its own edits.
//!
//! An editor is an overlay, and every read it makes of the document has to go
//! through that overlay or the second edit starts from the file and discards
//! the first. Three places did not: two helpers each re-implemented "read the
//! catalog through the overlay", the `/NeedAppearances` clean-up read the
//! file's catalog and wrote it back, and the field walk read the file's tree —
//! so a field the editor had put was invisible to `fields()` and `fill_field`
//! in the same editor. Each test here is one of those, saved and reopened
//! where the claim is about the file.

mod written_support;

use std::path::PathBuf;
use std::sync::Arc;

use tinker_pdf_cos::{
    fields, form::needs_appearances, name_tree, trees, CosDocument, Dict, DocumentEditor,
    FieldValue, Name, ObjRef, Object, PdfString, Resolve, WriteMode, WriteOptions,
};
#[cfg(feature = "signing")]
use tinker_pdf_cos::{DigestAlgorithm, SignRefused, Signer, SigningRequest, SigningTarget};
#[cfg(feature = "scripts")]
use tinker_pdf_cos::{ScriptPolicy, Trigger};

fn form_fixture() -> Arc<CosDocument> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testdata/form-fields.pdf");
    let bytes = std::fs::read(&path).expect("the form fixture");
    Arc::new(CosDocument::open(bytes).expect("it opens"))
}

fn incremental() -> WriteOptions {
    WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    }
}

fn reopen(editor: &DocumentEditor) -> CosDocument {
    CosDocument::open(held_save("reopen", editor, &incremental())).expect("the save reopens")
}

fn name_of(doc: &CosDocument, object: Option<&Object>) -> Option<String> {
    let name = object?.as_name()?;
    Some(String::from_utf8_lossy(&doc.name_bytes(name)?).into_owned())
}

/// Two catalog edits compose, and a third made by the form filler — which
/// rewrites the catalog because this fixture's `/AcroForm` is direct — keeps
/// both.
///
/// The filler used to read the catalog from the file and write that back, so
/// every catalog change before a fill was silently undone by it.
#[test]
fn catalog_edits_compose_with_each_other_and_with_a_fill() {
    let doc = form_fixture();
    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    let lang = editor.intern(b"Lang");
    let mode = editor.intern(b"PageMode");
    let outlines = editor.intern(b"UseOutlines");
    assert!(editor.update_catalog(|c| {
        c.insert(lang, Object::String(PdfString::literal(b"en-GB".to_vec())));
    }));
    assert!(editor.update_catalog(|c| {
        c.insert(mode, Object::Name(outlines));
    }));
    let seen = editor.catalog().expect("a catalog");
    assert!(seen.get(lang).is_some() && seen.get(mode).is_some(), "both");

    assert!(editor.set_field_value("notes", "filled"));

    let saved = reopen(&editor);
    let catalog = saved.catalog().expect("the saved catalog");
    assert_eq!(
        catalog
            .get(saved.intern(b"Lang"))
            .and_then(Object::as_string),
        Some(&PdfString::literal(b"en-GB".to_vec())),
        "the first edit survived the second and the fill"
    );
    assert_eq!(
        name_of(&saved, catalog.get(saved.intern(b"PageMode"))).as_deref(),
        Some("UseOutlines")
    );
    assert!(!needs_appearances(&saved), "and the fill cleared the flag");
}

/// A field the editor puts and lists in `/Fields` is a field: `fields()`
/// finds it before anything is saved, `fill_field` fills it and draws its
/// widget, and the saved file agrees.
#[test]
fn a_field_the_editor_puts_is_a_field_before_saving() {
    let doc = form_fixture();
    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    let page = editor.page_refs()[0];

    let field = editor.allocate();
    let mut dict = tinker_pdf_cos::Dict::new();
    dict.insert(Name::TYPE, Object::Name(editor.intern(b"Annot")));
    dict.insert(
        editor.intern(b"Subtype"),
        Object::Name(editor.intern(b"Widget")),
    );
    dict.insert(editor.intern(b"FT"), Object::Name(editor.intern(b"Tx")));
    dict.insert(
        editor.intern(b"T"),
        Object::String(PdfString::literal(b"added".to_vec())),
    );
    dict.insert(
        editor.intern(b"Rect"),
        Object::Array(vec![
            Object::Int(20),
            Object::Int(20),
            Object::Int(200),
            Object::Int(40),
        ]),
    );
    dict.insert(editor.intern(b"P"), Object::Ref(page));
    editor.put(field, Object::Dict(dict));

    let acroform = editor.intern(b"AcroForm");
    let fields_key = editor.intern(b"Fields");
    assert!(editor.update_catalog(|catalog| {
        let Some(Object::Dict(mut form)) = catalog.get(acroform).cloned() else {
            panic!("the fixture's /AcroForm is direct");
        };
        let mut list = form
            .get_array(fields_key)
            .map(<[Object]>::to_vec)
            .unwrap_or_default();
        list.push(Object::Ref(field));
        form.insert(fields_key, Object::Array(list));
        catalog.insert(acroform, Object::Dict(form));
    }));

    let found = editor
        .fields()
        .into_iter()
        .find(|f| f.name == "added")
        .expect("fields() sees a field the editor put");
    assert_eq!(found.reference, field);
    assert_eq!(found.widgets, vec![field], "merged field and widget");

    let skipped = editor
        .fill_field("added", "overlay")
        .expect("the added field takes a value");
    assert!(
        skipped.is_empty(),
        "its /Rect is in the overlay, and the widget is drawn: {skipped:?}"
    );
    assert_eq!(
        editor
            .fields()
            .into_iter()
            .find(|f| f.name == "added")
            .map(|f| f.value),
        Some(FieldValue::Text("overlay".to_string()))
    );

    let saved = reopen(&editor);
    let reread = fields(&saved)
        .into_iter()
        .find(|f| f.name == "added")
        .expect("and the saved file has it");
    assert_eq!(reread.value, FieldValue::Text("overlay".to_string()));
    assert!(fields(&saved).len() > fields(&doc).len());
}

/// A form the editor put together is a form before it is saved: a calculation
/// runs in the order of the `/CO` it wrote, with the helpers of the document
/// scripts it wrote (12.7.2, 7.7.4), and a field without a default of its own
/// is reset to that of the field it is in (12.7.5.3).
#[cfg(feature = "scripts")]
#[test]
fn a_form_the_editor_puts_together_calculates_and_resets_before_saving() {
    let mut editor = DocumentEditor::new(form_fixture());
    let page = editor.page_refs()[0];
    let text = |text: &str| Object::String(PdfString::literal(text.as_bytes().to_vec()));
    let action = |editor: &DocumentEditor, script: &str| {
        let mut action = Dict::new();
        action.insert(
            editor.intern(b"S"),
            Object::Name(editor.intern(b"JavaScript")),
        );
        action.insert(editor.intern(b"JS"), text(script));
        Object::Dict(action)
    };
    let mut field = |name: &str, entries: Vec<(&[u8], Object)>| {
        let r = editor.allocate();
        let mut dict = Dict::new();
        dict.insert(editor.intern(b"T"), text(name));
        dict.insert(editor.intern(b"FT"), Object::Name(editor.intern(b"Tx")));
        for (key, value) in entries {
            dict.insert(editor.intern(key), value);
        }
        editor.put(r, Object::Dict(dict));
        r
    };
    let rect = |at: i64| Object::Array([10, at, 100, at + 20].map(Object::Int).to_vec());

    // The total is listed before what it is worked out from.
    let scripts = [
        ("total", "event.value = ten(getField('sub').value);"),
        ("sub", "event.value = 3;"),
    ];
    let calculated: Vec<ObjRef> = scripts
        .iter()
        .zip([100, 140])
        .map(|((name, _), at)| field(name, vec![(&b"Rect"[..], rect(at)), (b"V", text("0"))]))
        .collect();
    let group = field("group", vec![(b"DV", text("default"))]);
    let kid = field(
        "kid",
        vec![
            (b"Rect", rect(180)),
            (b"V", text("typed")),
            (b"Parent", Object::Ref(group)),
        ],
    );

    for (r, (_, script)) in calculated.iter().zip(scripts) {
        let Some(Object::Dict(mut dict)) = editor.get(*r) else {
            panic!("a field");
        };
        let mut actions = Dict::new();
        actions.insert(editor.intern(b"C"), action(&editor, script));
        dict.insert(editor.intern(b"AA"), Object::Dict(actions));
        dict.insert(editor.intern(b"P"), Object::Ref(page));
        editor.put(*r, Object::Dict(dict));
    }
    let kids = editor.intern(b"Kids");
    let Some(Object::Dict(mut dict)) = editor.get(group) else {
        panic!("a field");
    };
    dict.insert(kids, Object::Array(vec![Object::Ref(kid)]));
    editor.put(group, Object::Dict(dict));

    let helper = action(&editor, "function ten(x) { return x * 10; }");
    let helpers = editor
        .add_name_tree(vec![(b"helpers".to_vec(), helper)])
        .expect("written");
    let refs = |refs: &[ObjRef]| Object::Array(refs.iter().copied().map(Object::Ref).collect());
    let [form, order, listed, names, scripts] =
        [&b"AcroForm"[..], b"CO", b"Fields", b"Names", b"JavaScript"].map(|key| editor.intern(key));
    assert!(editor.update_catalog(|catalog| {
        let mut said = catalog.get_dict(form).cloned().expect("it is direct");
        said.insert(order, refs(&[calculated[1], calculated[0]]));
        said.insert(listed, refs(&[calculated[0], calculated[1], group]));
        catalog.insert(form, Object::Dict(said));
        let mut tree = Dict::new();
        tree.insert(scripts, Object::Ref(helpers));
        catalog.insert(names, Object::Dict(tree));
    }));

    let value = |editor: &DocumentEditor, name: &str| {
        let fields = editor.fields();
        let field = fields.into_iter().find(|field| field.name == name);
        field.expect("a field").value
    };
    let policy = ScriptPolicy::default().allow(Trigger::Document);
    editor.recalculate_under(policy).expect("the pass runs");
    assert_eq!(value(&editor, "total"), FieldValue::Text("30".to_string()));

    assert_eq!(
        value(&editor, "group.kid"),
        FieldValue::Text("typed".to_string())
    );
    editor.reset_form();
    assert_eq!(
        value(&editor, "group.kid"),
        FieldValue::Text("default".to_string())
    );
}

/// A font the editor adds is measured by its own widths, though they are an
/// object of the editor's as well and its entry in `/DR` is no reference: a
/// line set to the right ends where its widths say.
#[test]
fn a_font_the_editor_adds_is_measured_by_its_own_widths() {
    let mut editor = DocumentEditor::new(form_fixture());
    let widths = editor.allocate();
    editor.put(widths, Object::Array(vec![Object::Int(900); 2]));
    let mut font = Dict::new();
    for (key, value) in [
        (&b"Type"[..], Object::Name(editor.intern(b"Font"))),
        (b"Subtype", Object::Name(editor.intern(b"Type1"))),
        (b"BaseFont", Object::Name(editor.intern(b"Own"))),
        (b"FirstChar", Object::Int(65)),
        (b"LastChar", Object::Int(66)),
        (b"Widths", Object::Ref(widths)),
    ] {
        font.insert(editor.intern(key), value);
    }

    let field = editor
        .fields()
        .into_iter()
        .find(|field| field.name == "notes")
        .expect("the fixture's");
    let Some(Object::Dict(mut dict)) = editor.get(field.reference) else {
        panic!("a field");
    };
    let da = PdfString::literal(b"/Own 10 Tf".to_vec());
    dict.insert(editor.intern(b"DA"), Object::String(da));
    dict.insert(editor.intern(b"Q"), Object::Int(2));
    dict.insert(editor.intern(b"Ff"), Object::Int(0));
    dict.insert(
        editor.intern(b"Rect"),
        Object::Array([0, 0, 100, 20].map(Object::Int).to_vec()),
    );
    editor.put(field.reference, Object::Dict(dict));
    let [form, dr, fonts, own] =
        [&b"AcroForm"[..], b"DR", b"Font", b"Own"].map(|key| editor.intern(key));
    assert!(editor.update_catalog(|catalog| {
        let mut said = catalog.get_dict(form).cloned().expect("it is direct");
        let mut listed = Dict::new();
        listed.insert(own, Object::Dict(font));
        let mut resources = Dict::new();
        resources.insert(fonts, Object::Dict(listed));
        said.insert(dr, Object::Dict(resources));
        catalog.insert(form, Object::Dict(said));
    }));

    assert!(editor.fill_field("notes", "AB").expect("filled").is_empty());
    let Some(Object::Dict(widget)) = editor.get(field.widgets[0]) else {
        panic!("a widget");
    };
    let drawn = editor.resolve_key(&widget, editor.intern(b"AP"));
    let drawn = drawn
        .as_dict()
        .and_then(|ap| ap.get_ref(editor.intern(b"N")));
    let drawn = editor.stream_bytes(drawn.expect("an appearance"));
    let drawn = String::from_utf8(drawn.expect("a stream")).expect("ASCII");
    // Two units short of the right edge, less two characters of nine units.
    assert!(drawn.contains("1 0 0 1 80.00 "), "{drawn}");
}

/// `/NeedAppearances` is cleared from the form the editor's catalog names,
/// not the file's.
///
/// Here the editor moves `/AcroForm` into an object of its own and sets the
/// flag there. The clean-up used to find the file's direct `/AcroForm`, clean
/// that, and write the file's catalog back over the editor's — so the flag
/// was "cleared" by pointing the catalog back at a form the editor had
/// replaced.
#[test]
fn clearing_the_rebuild_request_sees_the_editors_catalog() {
    let doc = form_fixture();
    let mut editor = DocumentEditor::new(Arc::clone(&doc));
    let acroform = editor.intern(b"AcroForm");
    let flag = editor.intern(b"NeedAppearances");

    let mut form = editor
        .catalog()
        .and_then(|c| c.get_dict(acroform).cloned())
        .expect("the fixture's /AcroForm is direct");
    form.insert(flag, Object::Bool(true));
    let moved = editor.allocate();
    editor.put(moved, Object::Dict(form));
    assert!(editor.update_catalog(|c| {
        c.insert(acroform, Object::Ref(moved));
    }));

    assert!(editor.set_field_value("notes", "filled"));

    let saved = reopen(&editor);
    let catalog = saved.catalog().expect("a catalog");
    assert_eq!(
        catalog.get_ref(saved.intern(b"AcroForm")),
        Some(moved),
        "the catalog still names the form the editor moved it to"
    );
    assert!(!needs_appearances(&saved), "and that form's flag is gone");
}

/// Trees are read through the overlay too, so a tree the editor has written
/// can be read back before it is saved.
#[test]
fn a_tree_the_editor_wrote_reads_through_the_editor() {
    let mut editor = DocumentEditor::new(form_fixture());
    let entries: Vec<(Vec<u8>, Object)> = (0..100)
        .map(|i| (format!("k{i:03}").into_bytes(), Object::Int(i)))
        .collect();
    let root = editor.add_name_tree(entries.clone()).expect("written");
    assert_eq!(trees::name_tree_in(&editor, root), entries);
    assert_eq!(
        trees::name_tree_lookup_in(&editor, root, b"k042"),
        Some(Object::Int(42))
    );
    // The document underneath has none of it.
    assert!(name_tree(editor.document(), root).is_empty());
}

/// The editor's `Resolve` sees a deletion as null and an overlay stream as
/// its dictionary, which is what `DocumentEditor::get` answers.
#[test]
fn the_view_agrees_with_get() {
    let mut editor = DocumentEditor::new(form_fixture());
    let catalog_ref = editor
        .document()
        .trailer()
        .get_ref(Name::ROOT)
        .expect("a root");
    let seen = Resolve::get(&editor, catalog_ref).expect("the catalog");
    assert_eq!(Some(seen.as_ref().clone()), editor.get(catalog_ref));

    let gone = ObjRef::new(5, 0);
    editor.delete(gone);
    assert_eq!(
        Resolve::get(&editor, gone).expect("null").as_ref(),
        &Object::Null
    );
}

/// Records the digest; the blob is not a signature and nothing parses it.
#[cfg(feature = "signing")]
struct Recorder(std::cell::RefCell<Vec<u8>>);

#[cfg(feature = "signing")]
impl Signer for Recorder {
    fn digest_algorithm(&self) -> DigestAlgorithm {
        DigestAlgorithm::Sha256
    }

    fn sign(&self, digest: &[u8]) -> Result<Vec<u8>, SignRefused> {
        *self.0.borrow_mut() = digest.to_vec();
        Ok(vec![0x30; 64])
    }
}

/// A certifying signature's `/Perms /DocMDP` reaches the file (12.8.4).
///
/// `certify` wrote it into the editor *after* the object set for the update
/// had been taken, so the catalog change was made and never saved: the
/// signature's own `/Reference` still said DocMDP, which is why reading the
/// certification back never noticed.
#[cfg(feature = "signing")]
#[test]
fn a_certified_save_writes_perms_into_the_catalog() {
    let mut editor = DocumentEditor::new(form_fixture());
    let signer = Recorder(std::cell::RefCell::new(Vec::new()));
    let mut request = SigningRequest::new(
        SigningTarget::NewInvisibleField {
            name: "Certifier".to_string(),
        },
        &signer,
    );
    request.certification = Some(tinker_pdf_cos::Certification::NoChanges);
    let signed = editor
        .save_signed(&incremental(), &request)
        .expect("signing succeeds");
    written_support::rewritten(
        "a certified save writes perms into the catalog",
        editor.document().bytes(),
        &signed,
    );

    let saved = CosDocument::open(signed).expect("reopens");
    let catalog = saved.catalog().expect("a catalog");
    let perms = saved.resolve_key(&catalog, saved.intern(b"Perms"));
    let docmdp = perms
        .as_dict()
        .and_then(|p| p.get_ref(saved.intern(b"DocMDP")))
        .expect("/Perms /DocMDP names the signature");
    let field = fields(&saved)
        .into_iter()
        .find(|f| f.name == "Certifier")
        .expect("the signature field");
    let value = saved
        .get(field.reference)
        .ok()
        .and_then(|o| o.as_dict().and_then(|d| d.get_ref(saved.intern(b"V"))));
    assert_eq!(Some(docmdp), value, "the same signature dictionary");
    // And the catalog kept the form: certification is one more catalog edit.
    assert!(catalog.get(saved.intern(b"AcroForm")).is_some());
}

/// A stream the editor holds with a `/Filter` is read decoded.
///
/// `import_page` copies a page's content streams as the file stored them —
/// compressed bytes and a dictionary naming the filter — and
/// `stream_bytes`, which every overlay read of a stream goes through, handed
/// those bytes back as if they were content. `append_content` then spliced the
/// deflate stream into the page as operators, and the imported page drew
/// nothing it had drawn.
#[test]
fn an_imported_pages_filtered_content_reads_decoded() {
    let mut builder = tinker_pdf_cos::DocumentBuilder::new();
    builder.add_base_font(b"F0", b"Helvetica");
    builder.add_page(200.0, 100.0, |page| {
        // Enough of it that deflate makes it smaller, or the writer keeps it
        // plain and there is no filter to test.
        for line in 0..40 {
            page.text(b"F0", 12.0, 10.0, f64::from(line) * 2.0, "imported words");
        }
    });
    let plain = Arc::new(
        CosDocument::open(built(
            "an imported pages filtered content reads decoded",
            builder,
        ))
        .expect("it opens"),
    );
    let packed = held_save(
        "an imported pages filtered content reads decoded",
        &DocumentEditor::new(plain),
        &WriteOptions {
            compress: true,
            ..WriteOptions::default()
        },
    );
    let source = CosDocument::open(packed).expect("the compressed copy opens");
    let first = &tinker_pdf_cos::pages::collect(&source)[0];
    let content = tinker_pdf_cos::pages::contents(&source, first)
        .first()
        .copied()
        .expect("a content stream");
    let stored = source.get(content).expect("it loads");
    assert!(
        stored
            .as_stream()
            .is_some_and(|s| s.dict.get(Name::FILTER).is_some()),
        "the premise: the source's content is filtered"
    );

    let mut editor = DocumentEditor::new(form_fixture());
    editor.import_page(&source, 0, 1).expect("imported");
    assert!(editor.append_content(1, b"0 0 1 rg 0 0 5 5 re f"));

    let saved = reopen(&editor);
    let page = &tinker_pdf_cos::pages::collect(&saved)[1];
    let text =
        String::from_utf8_lossy(&tinker_pdf_cos::pages::content_bytes(&saved, page)).into_owned();
    assert!(
        text.contains("(imported words) Tj"),
        "the imported drawing survives the append: {text:?}"
    );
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
