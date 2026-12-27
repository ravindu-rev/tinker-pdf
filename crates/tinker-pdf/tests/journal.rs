//! The engine's passes over an editor in its journal (`docs/features/editing.md`, *Undoing
//! and doing again*): each is one entry, however many operations it is made of, and is
//! undone and done again whole.
//!
//! What an entry restores is held for every operation of the editor by itself in
//! `crates/tinker-pdf-cos/tests/journal.rs`. The passes are made of those, so what is held
//! here is that each is one of them: over some of every kind, and by the sources over all.

mod epub_support;
mod pagination_support;
mod render_support;
mod written_support;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use pagination_support::{band, pages, report, style, DATE};
use tinker_pdf::content_filter::{self, ContentEdits, ContentFilter, ContentOperation};
use tinker_pdf::form_actions;
use tinker_pdf::form_data::{
    self, AnnotationExport, AnnotationImport, FdfFile, FormData, KnownAnnotations,
};
use tinker_pdf::form_detect;
use tinker_pdf::geometry::{self, Bleed, BoxExtent, Insets, PaperSize, Resize};
use tinker_pdf::overlay::{Overlay, PageMap};
use tinker_pdf::page_objects::{self, Edit};
use tinker_pdf::pagination::{BatesCounter, HeaderFooter, Parity, Tokens};
use tinker_pdf::print_marks::{self, PrintMarks};
use tinker_pdf::recolour::{self, DeviceSpace, RecolourOptions};
use tinker_pdf::review::{self, State};
use tinker_pdf::signature;
use tinker_pdf::structure_edit::{self, ElementPlace, ElementRole, RemovedKids};
use tinker_pdf::thumbnails::{self, ThumbnailOptions};
use tinker_pdf::toc::TableOfContents;
use tinker_pdf::typeset::{SetText, TextStyle};
use tinker_pdf::watermark::{Watermark, WatermarkSource};
use tinker_pdf::wrapper::{self, NewEncryptedPayload};
use tinker_pdf::write::ContentPolicy;
use tinker_pdf::{
    annotate, bates, clean, outline_text, redact, trim, write, Annotation, ArchivalLevel,
    ArchivalPart, ArchivalProfile, DestKind, Dict, Document, DocumentBuilder, DocumentEditor,
    Encryption, FieldKind, FieldValue, HostResources, JournalError, Merge, MergeOptions, Name,
    NewField, NewFieldKind, ObjRef, Object, OutlineEntry, PageBoundary, PayloadEncryption,
    PdfString, Rect, ResourceName, ResourceProvider, SaveOptions, StampPlacement, Stamps, Target,
    WriteMode, WriteOptions,
};

/// A pass over a document that changes something.
struct Row {
    /// What its entry in the journal is called.
    name: &'static str,
    document: fn() -> Document,
    /// What has to be done before it.
    before: fn(&mut DocumentEditor),
    run: fn(&Document, &mut DocumentEditor),
}

fn row(name: &'static str, run: fn(&Document, &mut DocumentEditor)) -> Row {
    after(name, |_| {}, run)
}

fn after(
    name: &'static str,
    before: fn(&mut DocumentEditor),
    run: fn(&Document, &mut DocumentEditor),
) -> Row {
    Row {
        name,
        document: || report("a report", 3, false),
        before,
        run,
    }
}

const PAGES: [u32; 3] = [0, 1, 2];
const RECT: Rect = Rect {
    x0: 90.0,
    y0: 140.0,
    x1: 170.0,
    y1: 215.0,
};

fn square() -> Annotation {
    Annotation::square((20.0, 20.0, 80.0, 60.0))
}

fn noted(editor: &mut DocumentEditor) {
    annotate::add(editor, 0, &square()).expect("a square");
}

/// Puts a signature field on the first page, `Seal`, with what is read as a signature in it,
/// which certifies the document.
fn certified(editor: &mut DocumentEditor) {
    let kind = NewFieldKind::Signature {
        page: 0,
        rect: RECT,
    };
    let field = editor.add_field(&NewField::new("Seal", kind));
    let field = field.expect("a field");
    let entry = |editor: &DocumentEditor, key: &[u8], value: Object| {
        let mut dict = Dict::new();
        dict.insert(editor.intern(key), value);
        dict
    };
    let method = Object::Name(editor.intern(b"DocMDP"));
    let reference = entry(editor, b"TransformMethod", method);
    let references = Object::Array(vec![Object::Dict(reference)]);
    let mut signature = entry(editor, b"Reference", references);
    let range = [0, 10, 20, 30].map(Object::Int);
    signature.insert(editor.intern(b"ByteRange"), Object::Array(range.to_vec()));
    let dict = editor.get(field).expect("the field");
    let mut dict = dict.as_dict().expect("a dictionary").clone();
    dict.insert(editor.intern(b"V"), Object::Dict(signature));
    editor.put(field, Object::Dict(dict));
}

/// A second signature field, `Approval`, whose signature says nothing of the document.
fn approved(editor: &mut DocumentEditor) {
    certified(editor);
    let approval = editor
        .fields()
        .into_iter()
        .find(|field| field.name == "Seal");
    let field = approval.expect("the field").reference;
    let dict = editor.get(field).expect("the field");
    let mut dict = dict.as_dict().expect("a dictionary").clone();
    let value = editor.intern(b"V");
    let signature = dict
        .get(value)
        .and_then(Object::as_dict)
        .expect("its value");
    let of_it = |(key, _): &&(Name, Object)| *key == editor.intern(b"ByteRange");
    let signature: Dict = signature.iter().filter(of_it).cloned().collect();
    dict.insert(value, Object::Dict(signature));
    editor.put(field, Object::Dict(dict));
}

/// Puts a note that has a name and a window on the first page.
fn named(editor: &mut DocumentEditor) -> ObjRef {
    let mut note = Annotation::text((20.0, 20.0, 40.0, 40.0), "There");
    note.unique_name = Some("note".to_owned());
    let note = annotate::add(editor, 0, &note).expect("a note");
    let window = Annotation::popup_window(note, (60.0, 20.0, 160.0, 80.0));
    annotate::add(editor, 0, &window).expect("its window");
    note
}

fn pressed(editor: &mut DocumentEditor) {
    let marks = PrintMarks::new(Tokens::new(DATE));
    marks.add(editor).expect("marks");
}

fn numbered() -> HeaderFooter {
    let mut texts = HeaderFooter::new(Tokens::new(DATE));
    texts.header = band("Report", "", "{page}");
    texts
}

fn headed(editor: &mut DocumentEditor) {
    numbered().add(editor, &style()).expect("a header");
}

fn marked(editor: &mut DocumentEditor) {
    let style = style();
    let text = WatermarkSource::Text {
        text: "Draft",
        style: &style,
        color: None,
    };
    let added = Watermark::new(DATE).add(editor, text);
    added.expect("a watermark");
}

fn outlined(editor: &mut DocumentEditor) {
    let entry = OutlineEntry {
        title: "The first page".to_owned(),
        target: Some(Target::Page {
            index: 0,
            view: DestKind::Fit,
        }),
        ..OutlineEntry::default()
    };
    assert!(editor.set_outline(&[entry]));
}

/// A page whose two paragraphs are in a section of a structure tree.
fn in_a_tree() -> Document {
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_base_font(b"F1", b"Helvetica"));
    builder.add_page(200.0, 200.0, |page| {
        page.tagged(b"Sect", |page| {
            for (y, text) in [(150.0, "one"), (130.0, "two")] {
                page.tagged(b"P", |page| page.text(b"F1", 12.0, 20.0, y, text));
            }
        });
    });
    written_support::authored("a page in a structure tree", builder.finish())
}

/// The elements of a document, each before what is in it.
fn elements(document: &Document) -> Vec<ObjRef> {
    let tree = document.structure().expect("a tree");
    let elements = tree.elements().into_iter();
    elements.filter_map(|element| element.reference).collect()
}

fn form() -> Document {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/form-fields.pdf");
    Document::open(std::fs::read(path).expect("the fixture")).expect("it opens")
}

/// What an FDF file says of a text field of `form`: a value, its flags and an action, and a
/// script for the document.
fn said_of_a_text(form: &Document) -> FdfFile {
    let fields = form.form_fields();
    let text = fields.iter().find(|field| field.kind == FieldKind::Text);
    let action = "<< /S /Named /N /NextPage >>";
    let file = format!(
        "%FDF-1.2\n1 0 obj << /FDF << /Fields [<< /T ({}) /V (another) /SetFf 2 /SetF 2 \
         /A {action} >>] /JavaScript << /Doc [(new) (var added;)] >> >> >> endobj\n\
         trailer << /Root 1 0 R >>\n%%EOF\n",
        text.expect("a text field").name
    );
    FdfFile::read(file.as_bytes()).expect("it is read")
}

/// An FDF file with a page of another file, and the host that has this: a document whose page is
/// called `T` and has a text field.
fn of_another_file() -> (FdfFile, HostResources) {
    struct Shelf;
    impl ResourceProvider for Shelf {
        fn resource(&self, _: &ResourceName) -> Option<Vec<u8>> {
            let document: &[u8] = b"%PDF-1.7\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R /Names << \
                /Pages << /Names [(T) 3 0 R] >> >> /AcroForm << /Fields [4 0 R] \
                /DA (/Courier 9 Tf) /DR << /Font << /Courier 5 0 R >> >> >> >>\nendobj\n\
                2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n\
                3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 90 90] /Resources << >> \
                /Annots [4 0 R] >>\nendobj\n\
                4 0 obj\n<< /Subtype /Widget /T (a) /FT /Tx /Rect [0 0 90 20] >>\nendobj\n\
                5 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Courier >>\nendobj\n\
                trailer\n<< /Root 1 0 R >>\n%%EOF";
            Some(document.to_vec())
        }
    }
    let file = b"%FDF-1.3\n1 0 obj << /FDF << /Pages [<< /Templates [<< /TRef << /Name (T) \
        /F (forms.pdf) >> /Fields [<< /T (a) /V (x) >>] >>] >>] >> >> endobj\n\
        trailer << /Root 1 0 R >>\n%%EOF\n";
    let file = FdfFile::read(file).expect("it is read");
    (file, HostResources::new(Arc::new(Shelf)))
}

/// A document whose one page is set in a face that is embedded whole.
fn whole_face() -> Document {
    let mut builder = DocumentBuilder::new();
    builder.set_language("en");
    builder.set_subset_fonts(false);
    let mut page = builder.begin_page(200.0, 100.0);
    let style: TextStyle = style();
    let set = builder.set_text(&mut page, &style, 20.0, 50.0, "set");
    assert!(set.is_some());
    builder.push_page(page);
    written_support::authored("a face embedded whole", builder.finish())
}

/// A document whose one page has an empty box and no form.
fn flat() -> Document {
    let mut builder = DocumentBuilder::new();
    builder.set_language("en");
    builder.add_page(200.0, 100.0, |page| page.raw(b"20 40 160 20 re S"));
    written_support::authored("a flat form", builder.finish())
}

/// Takes every `re` out of what it reads.
struct NoBoxes;

impl ContentFilter for NoBoxes {
    fn operation(&mut self, operation: &ContentOperation<'_>, edits: &mut ContentEdits<'_>) {
        if operation.operator() == b"re" {
            edits.remove();
        }
    }
}

fn passes() -> Vec<Row> {
    vec![
        row("annotate::add", |_, editor| noted(editor)),
        after("annotate::update", noted, |_, editor| {
            let of = annotate::reference_of(editor, 0, 0).expect("the square");
            let mut square = square();
            square.contents = Some("another".to_owned());
            annotate::update(editor, of, &square).expect("a square");
        }),
        after("annotate::remove", noted, |_, editor| {
            let of = annotate::reference_of(editor, 0, 0).expect("the square");
            annotate::remove(editor, of).expect("a square");
        }),
        after("review::set_state", noted, |_, editor| {
            let of = annotate::reference_of(editor, 0, 0).expect("the square");
            let set = review::set_state(editor, of, "Ada", State::Accepted, DATE);
            set.expect("it is a comment");
        }),
        after("review::Summary::insert", noted, |_, editor| {
            let summary = review::Summary::new(&style());
            summary.insert(editor, 0).expect("its pages");
        }),
        Row {
            document: in_a_tree,
            ..row("structure_edit::add", |document, editor| {
                let place = ElementPlace::last_in(Some(elements(document)[0]));
                let role = ElementRole::new("P");
                structure_edit::add(editor, &place, &role).expect("a paragraph");
            })
        },
        Row {
            document: in_a_tree,
            ..row("structure_edit::set_role", |document, editor| {
                let role = ElementRole::new("H1");
                structure_edit::set_role(editor, elements(document)[1], &role).expect("a type");
            })
        },
        Row {
            document: in_a_tree,
            ..row("structure_edit::move_to", |document, editor| {
                let last = ElementPlace::last_in(None);
                structure_edit::move_to(editor, elements(document)[1], &last).expect("moved");
            })
        },
        Row {
            document: in_a_tree,
            ..row("structure_edit::remove", |document, editor| {
                let kept = RemovedKids::Kept;
                structure_edit::remove(editor, elements(document)[1], kept).expect("out");
            })
        },
        after("signature::clear", approved, |_, editor| {
            let cleared = signature::clear(editor, "Seal").expect("it is signed");
            assert!(cleared.covered_by.is_empty());
        }),
        after("signature::clear_certification", certified, |_, editor| {
            let cleared = signature::clear_certification(editor, "Seal");
            cleared.expect("it certifies");
        }),
        row("bates::BatesNumbering::number", |_, editor| {
            let mut numbering = bates::BatesNumbering::new(BatesCounter::default(), DATE);
            numbering.number(editor, &style()).expect("numbers");
        }),
        row("pagination::HeaderFooter::add", |_, editor| headed(editor)),
        after(
            "pagination::RecordedHeaderFooter::replace",
            headed,
            |_, editor| {
                let had = HeaderFooter::recorded(editor).remove(0);
                let mut texts = numbered();
                texts.tokens.pages = pages(2, None, Parity::All);
                had.replace(editor, &texts, &style()).expect("a header");
            },
        ),
        after(
            "pagination::RecordedHeaderFooter::remove",
            headed,
            |_, editor| {
                HeaderFooter::recorded(editor).remove(0).remove(editor);
            },
        ),
        row("watermark::Watermark::add", |_, editor| marked(editor)),
        after(
            "watermark::RecordedWatermark::remove",
            marked,
            |_, editor| {
                Watermark::recorded(editor).remove(0).remove(editor);
            },
        ),
        row("print_marks::PrintMarks::add", |_, editor| {
            pressed(editor);
        }),
        after("print_marks::remove", pressed, |_, editor| {
            print_marks::remove(editor, pages(1, None, Parity::All));
        }),
        row("geometry::set_boxes", |_, editor| {
            let extent = BoxExtent::At([10.0, 10.0, 290.0, 390.0]);
            let set = geometry::set_boxes(editor, &PAGES, PageBoundary::CropBox, extent);
            set.expect("boxes");
        }),
        after(
            "geometry::normalise_origins",
            |editor| {
                let boundary = PageBoundary::MediaBox;
                assert!(editor.set_page_boundary(0, boundary, 10.0, 10.0, 290.0, 390.0));
            },
            |_, editor| {
                geometry::normalise_origins(editor, &PAGES).expect("origins");
            },
        ),
        row("geometry::scale", |_, editor| {
            geometry::scale(editor, &PAGES, 0.5).expect("smaller pages");
        }),
        row("geometry::resize", |_, editor| {
            let to = Resize::to(PaperSize::A4);
            geometry::resize(editor, &PAGES, &to).expect("other paper");
        }),
        row("geometry::add_margins", |_, editor| {
            geometry::add_margins(editor, &PAGES, Insets::all(9.0)).expect("margins");
        }),
        row("geometry::add_bleed", |_, editor| {
            let added = geometry::add_bleed(editor, &PAGES, Insets::all(9.0), Bleed::Drawn);
            added.expect("a bleed");
        }),
        after(
            "geometry::flatten_rotation",
            |editor| assert!(editor.rotate_page(1, 90)),
            |_, editor| {
                geometry::flatten_rotation(editor, &PAGES).expect("upright pages");
            },
        ),
        row("clean::apply", |_, editor| {
            let _ = clean::apply(editor, &clean::CleanOptions::default());
        }),
        row("recolour::apply", |_, editor| {
            let gray = RecolourOptions::to(DeviceSpace::Cmyk);
            recolour::apply(editor, &gray).expect("another space");
        }),
        row("redact::apply", |_, editor| {
            let area = redact::Redaction {
                area: RECT,
                mark: true,
            };
            assert!(redact::apply(editor, 0, &[area]).is_some());
        }),
        row("redact::apply_with", |_, editor| {
            let area = redact::Redaction {
                area: RECT,
                mark: false,
            };
            let options = redact::RedactionOptions::default();
            assert!(redact::apply_with(editor, 0, &[area], &options).is_some());
        }),
        row("redact::flatten_to_image", |document, editor| {
            let flattened = redact::flatten_to_image(document, editor, &[0], 18.0);
            assert_eq!(flattened.expect("the page").len(), 1);
        }),
        after(
            "redact::apply_marks",
            |editor| {
                let Rect { x0, y0, x1, y1 } = RECT;
                let mark = Annotation::redact_rect((x0, y0, x1, y1));
                annotate::add(editor, 0, &mark).expect("a mark");
            },
            |_, editor| {
                let done = redact::apply_marks(editor, 0, &redact::RedactionOptions::default());
                assert_eq!(done.expect("the page").applied, 1);
            },
        ),
        row("trim::apply", |_, editor| {
            trim::apply(editor, &trim::TrimOptions::without(RECT)).expect("a trim");
        }),
        Row {
            document: whole_face,
            ..row("outline_text::apply", |_, editor| {
                let options = outline_text::OutlineOptions::default();
                outline_text::apply(editor, &options).expect("outlines");
            })
        },
        Row {
            document: flat,
            ..row("form_detect::create_fields", |document, editor| {
                let places = document.page(0).expect("a page").detected_fields().fields;
                let made = form_detect::create_fields(editor, 0, &places).expect("a field");
                assert_eq!(made.len(), 1);
            })
        },
        row("thumbnails::embed", |document, editor| {
            let options = ThumbnailOptions {
                longest: 16,
                gray: true,
            };
            let drawn = thumbnails::embed(document, editor, &PAGES, &options);
            drawn.expect("pictures");
        }),
        row("overlay::Overlay::lay", |_, editor| {
            let source = report("what is laid over it", 1, false);
            let laid = Overlay::over(PageMap::default()).lay(editor, &source);
            laid.expect("it is laid");
        }),
        row("wrapper::wrap", |_, editor| {
            let sealed = report("what is wrapped", 1, false).editor();
            let sealed = sealed.save(&WriteOptions {
                encryption: Some(Encryption {
                    user_password: "open".into(),
                    owner_password: "own".into(),
                    permissions: -1,
                    entropy: [7; 48],
                }),
                ..WriteOptions::default()
            });
            let payload = NewEncryptedPayload::new(sealed, PayloadEncryption::new("Standard"));
            wrapper::wrap(editor, &payload).expect("a cover");
        }),
        row("merge::Merge", |document, editor| {
            let mut merge = Merge::new(editor, MergeOptions::default());
            merge.append(document, "again").expect("it is put in");
            merge.append(document, "and again").expect("it is put in");
            let _ = merge.finish();
        }),
        after("toc::TableOfContents::insert", outlined, |_, editor| {
            let contents = TableOfContents::new(&style());
            contents.insert(editor, 0).expect("a table");
        }),
        Row {
            document: form,
            ..row("form_data::apply", |document, editor| {
                let mut data = FormData::from_fields(&document.form_fields());
                for field in &mut data.fields {
                    if let FieldValue::Text(text) = &mut field.value {
                        text.push_str(" and more");
                    }
                }
                form_data::apply(editor, &data).expect("it is filled in");
            })
        },
        // One takes the place of the page's own, with its window, and two are new.
        after(
            "form_data::import_annotations",
            |editor| {
                named(editor);
            },
            |document, editor| {
                let mut other = document.editor();
                let note = named(&mut other);
                let mut said = annotate::read(&other, note).expect("the note");
                said.contents = Some("Changed".to_owned());
                annotate::update(&mut other, note, &said).expect("it says so");
                for page in [1, 2] {
                    annotate::add(&mut other, page, &square()).expect("a square");
                }
                let exported = form_data::export_annotations(&other, &AnnotationExport::default());
                let how = AnnotationImport {
                    known: KnownAnnotations::Replace,
                    ..AnnotationImport::default()
                };
                let data = exported.expect("it is written").data;
                let told = form_data::import_annotations(editor, &data, &how).expect("it is read");
                assert_eq!(told.len(), 4);
            },
        ),
        Row {
            document: form,
            ..row("form_actions::import_data", |document, editor| {
                let fields = document.form_fields();
                let text = fields.iter().find(|field| field.kind == FieldKind::Text);
                let text = text.expect("a text field");
                let file = format!(
                    "%FDF-1.2\n1 0 obj << /FDF << /Fields [<< /T ({}) /V (another) >>] >> >> \
                     endobj\ntrailer << /Root 1 0 R >>\n%%EOF\n",
                    text.name
                );
                let done = form_actions::import_data(editor, file.as_bytes());
                assert_eq!(done.expect("it is read").filled.len(), 1);
            })
        },
        Row {
            document: form,
            ..row("form_data::FdfFile::apply", |document, editor| {
                let done = said_of_a_text(document).apply(editor);
                let done = done.expect("it is put in");
                assert_eq!((done.filled.len(), done.changed.len()), (1, 1));
            })
        },
        Row {
            document: form,
            ..row("form_actions::import_file", |document, editor| {
                let done = form_actions::import_file(editor, said_of_a_text(document));
                assert_eq!((done.filled.len(), done.changed.len()), (1, 1));
            })
        },
        Row {
            document: form,
            ..row("form_data::FdfFile::apply_with", |_, editor| {
                let (file, mut host) = of_another_file();
                let done = file.apply_with(editor, &mut host).expect("it is put in");
                assert_eq!((done.filled.len(), done.pages.len()), (1, 1));
            })
        },
        Row {
            document: form,
            ..row("form_actions::import_file_with", |_, editor| {
                let (file, mut host) = of_another_file();
                let done = form_actions::import_file_with(editor, file, &mut host);
                assert_eq!((done.filled.len(), done.pages.len()), (1, 1));
            })
        },
        row("content_filter::page", |_, editor| {
            content_filter::page(editor, 0, &mut NoBoxes).expect("it is read");
        }),
        row("content_filter::Pass", |_, editor| {
            let mut pass = content_filter::Pass::new(editor);
            for page in PAGES {
                pass.page(page, &mut NoBoxes).expect("it is read");
            }
        }),
        row("page_objects::apply", |_, editor| {
            let page = page_objects::read(editor, 0).expect("a page");
            let edits = [Edit::Remove { object: 0.into() }];
            page_objects::apply(editor, &page, &edits).expect("one is gone");
        }),
        row("stamps::Stamps::apply", |_, editor| {
            let mut stamps = Stamps::new(editor).expect("it is read");
            for page in PAGES {
                assert!(stamps.draw(page, StampPlacement::Over, |_, page| {
                    page.fill_rect(5.0, 5.0, 9.0, 9.0, 0.5);
                }));
            }
            assert!(stamps.apply(editor));
        }),
        Row {
            document: whole_face,
            ..row("write::save", |_, editor| {
                let _ = write::save(editor, &SaveOptions::default());
            })
        },
        Row {
            document: whole_face,
            ..row("write::save_archival", |_, editor| {
                let saved = write::save_archival(editor, &SaveOptions::default(), &basic());
                assert!(saved.is_ok(), "{:?}", saved.err());
            })
        },
    ]
}

/// A profile of PDF/A-2b.
fn basic() -> ArchivalProfile {
    ArchivalProfile {
        part: ArchivalPart::Two,
        level: Some(ArchivalLevel::B),
        destination_profile: tinker_pdf::SRGB_PROFILE.to_vec(),
        destination_space: tinker_pdf::DeviceSpace::Rgb,
        output_condition: "sRGB IEC 61966-2-1".to_owned(),
        language: None,
    }
}

/// A save under a profile that is refused is no entry, for it leaves the document as it was.
#[test]
fn a_save_that_is_refused_is_no_entry() {
    let mut editor = whole_face().editor();
    // A document of no part runs a script as it is opened (6.6.1).
    let [kind, is, script] = [b"S" as &[u8], b"JavaScript", b"JS"].map(|name| editor.intern(name));
    let mut action = Dict::new();
    action.insert(kind, Object::Name(is));
    let beep = PdfString::literal(b"app.beep();".to_vec());
    action.insert(script, Object::String(beep));
    let set = editor.set_entry("/Root/OpenAction", Object::Dict(action));
    set.expect("the document opens with it");
    editor.keep_journal();
    let was = saves(&editor);
    let refused = write::save_archival(&mut editor, &SaveOptions::default(), &basic());
    assert_eq!(refused.err().map(|not| not.findings.len()), Some(1));
    assert!(saves(&editor) == was);
    assert_eq!(editor.undo(), None);
}

/// What an editor writes of the state it is in: an update of the file, and a rewrite of it.
fn saves(editor: &DocumentEditor) -> [Vec<u8>; 2] {
    [WriteMode::Incremental, WriteMode::Rewrite].map(|mode| {
        editor.save(&WriteOptions {
            mode,
            ..WriteOptions::default()
        })
    })
}

/// Each pass is one entry by its name: undone, the document is what it was, and done again,
/// what the pass made of it.
#[test]
fn a_pass_is_one_entry_and_is_undone_whole() {
    for row in passes() {
        let Row {
            name,
            document,
            before,
            run,
        } = row;
        let document = document();
        let mut editor = document.editor();
        before(&mut editor);
        editor.keep_journal();
        let was = saves(&editor);
        run(&document, &mut editor);
        let is = saves(&editor);
        assert!(was != is, "{name} changed nothing");
        for save in &is {
            written_support::rewritten(name, document.cos().bytes(), save);
        }
        assert_eq!(editor.undo().as_deref(), Some(name));
        assert!(saves(&editor) == was, "{name}, undone");
        assert_eq!(editor.undo(), None, "{name} is one entry");
        assert_eq!(editor.redo().as_deref(), Some(name));
        assert!(saves(&editor) == is, "{name}, done again");
        assert_eq!(editor.redo(), None, "{name} is one entry");
    }
}

/// A merge that is not finished is no entry, and neither is one that puts in nothing.
#[test]
fn a_merge_that_is_dropped_is_no_entry() {
    let document = report("a report", 2, false);
    let mut editor = document.editor();
    editor.keep_journal();
    let was = saves(&editor);
    let mut merge = Merge::new(&mut editor, MergeOptions::default());
    merge.append(&document, "again").expect("it is put in");
    drop(merge);
    assert!(saves(&editor) == was);
    assert_eq!(editor.undo(), None);
    let _ = Merge::new(&mut editor, MergeOptions::default()).finish();
    assert_eq!(editor.undo(), None);
}

/// A snapshot writes what a save would and takes back what the passes of one do to the
/// document: the editor saves what it did, what is undone can still be done again, and the
/// journal has no entry of it. A save is an entry, and is undone as any other is.
#[test]
fn a_snapshot_leaves_the_editor_as_it_was() {
    let options = SaveOptions {
        content: ContentPolicy::Minify,
        ..SaveOptions::default()
    };
    let mut editor = whole_face().editor();
    editor.keep_journal();
    assert!(editor.rotate_page(0, 90));
    noted(&mut editor);
    assert_eq!(editor.undo().as_deref(), Some("annotate::add"));

    let (was, journal) = (saves(&editor), editor.journal());
    let snapshot = write::snapshot(&mut editor, &options);
    assert!(snapshot.content.report().is_some(), "the save has passes");
    assert_eq!(editor.journal(), journal, "it is no entry");
    assert!(saves(&editor) == was, "the editor is as it was");

    let whole = write::save(&mut editor, &options);
    assert!(snapshot.bytes == whole.bytes, "it wrote what the save does");
    assert!(
        saves(&editor) != was,
        "the passes of a save change the document"
    );
    written_support::authored("a snapshot", snapshot.bytes);
    assert_eq!(editor.undo().as_deref(), Some("write::save"));
    assert!(saves(&editor) == was, "which undoing it takes back");
}

/// The editor a document makes of a journal goes on as the one it is of would: it undoes and
/// does again what that did, and draws text in the faces of this build, where it carries any,
/// as every editor of a document does.
#[test]
fn a_document_goes_on_from_its_journal() {
    let file = report("a report", 3, false).cos().bytes().to_vec();
    let open = || Document::open(file.clone()).expect("it opens");
    let mut first = open().editor();
    first.keep_journal();
    headed(&mut first);
    marked(&mut first);
    noted(&mut first);
    assert_eq!(first.undo().as_deref(), Some("annotate::add"));
    let journal = first.save_journal(&file).expect("it is of this file");

    let mut again = open().resume(&journal).expect("it is of this file");
    // What it takes in memory is another number: the one of the file shares nothing with the
    // document it was opened over.
    let entries = |editor: &DocumentEditor| editor.journal().map(|all| (all.done, all.undone));
    assert_eq!(entries(&again), entries(&first));
    assert!(saves(&again) == saves(&first));
    let in_greek = || {
        let rect = (20.0, 20.0, 180.0, 60.0);
        Annotation::free_text(rect, "\u{3b1}\u{3b2}\u{3b3}", "/Helv 12 Tf 0 g")
    };
    for editor in [&mut first, &mut again] {
        annotate::add(editor, 1, &in_greek()).expect("a text");
    }
    assert!(
        saves(&again) == saves(&first),
        "both draw it in the same face"
    );
    while let Some(undone) = first.undo() {
        assert_eq!(again.undo(), Some(undone));
        assert!(saves(&again) == saves(&first));
    }
    assert_eq!(again.undo(), None);

    let other = report("another report", 2, false).resume(&journal);
    assert!(matches!(other, Err(JournalError::OtherBytes)));
}

/// What is entered by the value that holds the editor: a merge and a pass, for as long as
/// they last.
const HOLDERS: [&str; 2] = ["content_filter::Pass::new", "merge::Merge::new"];
/// What leaves the editor as it was, and is no entry.
const SNAPSHOT: &str = "write::snapshot";

/// The public functions in `source`, a file of the module `module`, that take an editor to
/// change it, each with whether the first thing it does is to begin an entry of its name.
fn changing(module: &str, source: &str) -> Vec<(String, bool)> {
    let lines: Vec<&str> = source.lines().collect();
    let (mut of, mut in_tests) = (None, false);
    let mut found = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        if *line == "}" {
            (of, in_tests) = (None, false);
        } else if line.starts_with("impl") && !line.ends_with('}') {
            let named = line.trim_start_matches(|c: char| c != ' ').trim_start();
            of = named.split(['<', ' ']).next();
        } else if *line == "#[cfg(test)]" {
            in_tests = lines.get(at + 1).is_some_and(|next| next.ends_with('{'));
        }
        let Some(rest) = line.trim_start().strip_prefix("pub fn ") else {
            continue;
        };
        let opens = |line: &&str| line.ends_with('{');
        let body = at + lines[at..].iter().position(opens).expect("it has a body") + 1;
        if in_tests || !lines[at..body].concat().contains("mut DocumentEditor") {
            continue;
        }
        let name = rest.split(['(', '<']).next();
        let path = [Some(module), of, name].into_iter().flatten();
        let name = path.collect::<Vec<_>>().join("::");
        let entry = format!("let _entry = editor.enter(\"{name}\");");
        found.push((name, lines[body].trim() == entry));
    }
    found
}

fn sources(under: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(under).expect("the sources are there") {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            sources(&path, found);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            found.push(path);
        }
    }
}

/// Every public function of this crate that takes an editor to change it begins an entry by
/// its own name, so a pass that is added is one entry too. What is not says here what it
/// needs.
#[test]
fn every_pass_begins_its_entry() {
    let under = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&under, &mut files);
    let (mut entries, mut others) = (Vec::new(), Vec::new());
    for file in files {
        let source = std::fs::read_to_string(&file).expect("it is read");
        let within = file.strip_prefix(&under).expect("it is in there");
        let module = within.iter().next().and_then(|first| first.to_str());
        let module = module.expect("a name").trim_end_matches(".rs");
        for (name, is_entry) in changing(module, &source) {
            match is_entry {
                true => entries.push(name),
                false => others.push(name),
            }
        }
    }
    for holder in HOLDERS {
        assert!(
            others.iter().any(|name| name == holder),
            "{holder} is not there"
        );
    }
    others.retain(|name| !HOLDERS.contains(&name.as_str()) && name != SNAPSHOT);
    let others = others.join(", ");
    assert!(
        others.is_empty(),
        "no entry of the journal: {others}. The body of each public function that takes an \
         editor to change it begins with `let _entry = editor.enter(\"its::path\");`, the path \
         it is named by here, so that whatever it does is one entry. One that makes a value \
         which holds the editor, and is entered for as long as that lasts, is named in \
         `HOLDERS` in this file instead"
    );
    assert!(entries.len() > 50, "{entries:?}");
    for row in passes() {
        let is_holder = HOLDERS.contains(&format!("{}::new", row.name).as_str());
        let is_there = entries.iter().any(|name| name == row.name);
        assert!(is_holder || is_there, "{} is no function", row.name);
    }
}
