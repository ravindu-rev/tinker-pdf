//! An edit of a document that has not all arrived (`docs/design/streaming-open.md`, *An
//! edit*). What is taken out of a document for another one is all of it or nothing: a copy
//! of a page whose font has not arrived would be without it for good, so a copy that comes
//! upon a part of a file that has not come is not made, leaves the document it was for as
//! that was, and is made when it is asked for again and the part is there. So is what a
//! redaction takes out, and whatever a host does in `DocumentEditor::if_arrived`, a save
//! too.
//!
//! The document here has each thing a page is drawn with, and each thing that is copied
//! beside its pages, in a part of the file of its own.

mod arriving_support;
mod icc_support;
mod render_support;
mod written_support;

use arriving_support::without_each_part;
use icc_support::{cmyk_proof_profile, grey_profile, rgb_profile};
use render_support::{raw_pdf, raw_stream};
use tinker_pdf::form_data::{
    export_annotations, import_annotations, AnnotationExport, AnnotationImport, FormDataError,
    KnownAnnotations,
};
use tinker_pdf::impose::{impose, Grid, ImposeError};
use tinker_pdf::overlay::{Overlay, OverlayError, PageMap};
use tinker_pdf::page_ranges::PageNumber;
use tinker_pdf::recolour::{self, DeviceSpace, RecolourOptions};
use tinker_pdf::redact::{self, FlattenError, Redaction, RedactionOptions};
use tinker_pdf::review::{self, MigrateError};
use tinker_pdf::watermark::{Watermark, WatermarkError, WatermarkSource};
use tinker_pdf::{
    annotate, Annotation, AppearanceKind, ArchivalLevel, ArchivalPart, ArchivalProfile,
    ArchivalRefusal, Artwork, DefectKind, Document, DocumentBuilder, DocumentEditor, ObjRef,
    Object, OpenError, OpenOptions, Rect, SourceMiss, WriteMode, WriteOptions,
};
use tinker_pdf_cos::{Date, Dict, GraftMap, PageForm};
use written_support::{rewritten, Expected};

/// The first of what the two pages are drawn with, in the document that is copied from.
const FONT: u32 = 8;
const PICTURE: u32 = 10;
const FORM: u32 = 12;
const LAYER: u32 = 14;

/// Two pages that are drawn with a font, a picture, a form with a word in it and a layer,
/// which is hidden, the first with a comment on it, in a document that says what it is to be
/// printed on.
fn a_file_of_parts() -> Vec<u8> {
    // A stream that nothing refers to, longer than what is asked of a source at once: what
    // stands on either side of it does not come together.
    let between = || raw_stream("", &[b' '; 5000]);
    let resources = "/Resources << /Font << /F0 8 0 R >> /XObject << /Im 10 0 R /Fm 12 0 R >> \
                     /Properties << /L0 14 0 R >> >>";
    let page = |entries: &str| {
        let page = format!("<< /Type /Page /Parent 2 0 R /Contents 6 0 R {resources} {entries} >>");
        page.into_bytes()
    };
    let picture: Vec<u8> = (0..64 * 64u32).map(|at| (at % 251) as u8).collect();
    let objects = [
        b"<< /Type /Catalog /Pages 2 0 R /OutputIntents 20 0 R /OCProperties 22 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 2 /Kids [3 0 R 4 0 R] >>".to_vec(),
        page("/MediaBox [0 0 300 200] /Annots [16 0 R]"),
        page("/MediaBox [0 0 200 300] /Rotate 90"),
        between(),
        raw_stream(
            "",
            b"BT /F0 12 Tf 20 150 Td (Copied whole) Tj ET\n\
              q 60 0 0 60 100 40 cm /Im Do Q\n/Fm Do\n\
              /OC /L0 BDC 0 0 1 rg 200 20 30 30 re f EMC\n",
        ),
        between(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec(),
        between(),
        raw_stream(
            "/Type /XObject /Subtype /Image /Width 64 /Height 64 /BitsPerComponent 8 \
             /ColorSpace /DeviceGray",
            &picture,
        ),
        between(),
        raw_stream(
            "/Type /XObject /Subtype /Form /BBox [0 0 300 200] \
             /Resources << /Font << /F0 8 0 R >> >>",
            b"1 0 0 rg 20 20 40 60 re f\n0 g BT /F0 12 Tf 22 44 Td (Under) Tj ET\n",
        ),
        between(),
        b"<< /Type /OCG /Name (Proof) >>".to_vec(),
        between(),
        b"<< /Type /Annot /Subtype /Square /Rect [20 145 100 165] /F 4 /NM (one) /T (Ada) \
          /Contents (Whole?) /C [1 0 0] /AP << /N 18 0 R >> >>"
            .to_vec(),
        between(),
        raw_stream(
            "/Type /XObject /Subtype /Form /BBox [20 145 100 165] /Resources << >>",
            b"1 0 0 RG 21 146 78 18 re S\n",
        ),
        between(),
        b"[<< /Type /OutputIntent /S /GTS_PDFX /OutputConditionIdentifier (parts) \
          /DestOutputProfile 21 0 R >>]"
            .to_vec(),
        raw_stream("/N 4", &cmyk_proof_profile()),
        b"<< /OCGs [14 0 R] /D 24 0 R >>".to_vec(),
        between(),
        b"<< /Order [14 0 R] /OFF [14 0 R] >>".to_vec(),
        between(),
    ];
    let bytes = raw_pdf(&objects);
    let bare = [Expected::Defect(DefectKind::BinaryCommentMissing)];
    written_support::expecting("a file of parts", bytes.as_slice(), &bare);
    bytes
}

/// What is copied into: a page that says what the first page of [`a_file_of_parts`] does.
fn a_file_to_copy_into() -> Vec<u8> {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F0", b"Helvetica");
    builder.add_page(300.0, 200.0, |page| {
        page.text(b"F0", 12.0, 20.0, 150.0, "Copied whole");
    });
    let bytes = builder.finish();
    written_support::authored("a file to copy into", bytes.as_slice());
    bytes
}

fn open(bytes: &[u8]) -> Document {
    Document::open(bytes.to_vec()).expect("it opens")
}

fn saved(editor: &DocumentEditor) -> Vec<u8> {
    editor.save(&WriteOptions::default())
}

const DATE: Date = Date {
    year: 2026,
    month: 1,
    day: 2,
    hour: 3,
    minute: 4,
    second: 5,
    utc_offset_minutes: Some(0),
};

/// What copies something of a document into the one an editor has, through a map of the
/// first that lasts as long as the editor: whether it did.
type Copies = fn(&mut DocumentEditor, &Document, &mut GraftMap) -> bool;

/// Whether an edit was made, which can only have failed for what has not arrived.
fn made<T, E: std::fmt::Debug>(edit: Result<T, E>, unread: fn(&E) -> bool) -> bool {
    if let Err(error) = &edit {
        assert!(unread(error), "{error:?}");
    }
    edit.is_ok()
}

/// Every way a document has of taking something out of another one.
const COPIES: [(&str, Copies); 12] = [
    ("pages", |editor, from, _| {
        editor.import_pages(from.cos(), &[0, 1], 1).is_some()
    }),
    ("a page through a map", |editor, _, map| {
        editor.graft_page(map, 0, 0).is_some()
    }),
    ("two pages through a map", |editor, _, map| {
        // The first of them stays while the second is asked for again.
        while editor.page_count() < 3 {
            let page = editor.page_count() - 1;
            if editor.graft_page(map, page, page + 1).is_none() {
                return false;
            }
        }
        true
    }),
    ("objects through a map", |editor, _, map| {
        let objects =
            [FONT, PICTURE, FORM, LAYER].map(|number| Object::Ref(ObjRef::new(number, 0)));
        let copy = editor.graft(map, &Object::Array(objects.to_vec()));
        let is_copy = copy.as_array().is_some_and(|copies| copies.len() == 4);
        assert!(is_copy || copy.is_null(), "{copy:?}");
        let copied = editor.intern(b"Copied");
        is_copy
            && editor.update_catalog(|catalog| {
                catalog.insert(copied, copy);
            })
    }),
    ("an object at a number of its own", |editor, _, map| {
        let checkpoint = editor.checkpoint();
        let to = editor.allocate();
        let is_there = editor.graft_as(map, ObjRef::new(FORM, 0), to);
        if !is_there {
            editor.restore(&checkpoint);
        }
        is_there
            && editor
                .add_resource(0, b"XObject", b"Copied", Object::Ref(to))
                .is_some()
    }),
    ("pages as forms", |editor, from, _| {
        let pages = [0, 1].map(|page| PageForm {
            page,
            matrix: None,
            entries: Dict::new(),
        });
        editor.import_pages_as_forms(from.cos(), &pages).is_some()
    }),
    ("pages as they are shown", |editor, from, _| {
        editor.import_shown_pages(from.cos(), &[0, 1]).is_some()
    }),
    ("what it is printed on", |editor, from, _| {
        editor.take_output_intents(from.cos())
    }),
    ("a page over another", |editor, from, _| {
        let overlay = Overlay::over(PageMap::every(PageNumber::FromStart(1)));
        made(overlay.lay(editor, from), |error| {
            matches!(
                error,
                OverlayError::Unreadable(tinker_pdf_cos::OpenError::SourceUnavailable(_))
            )
        })
    }),
    ("its comments", |editor, from, _| {
        made(review::migrate(from, editor), |error| {
            matches!(
                error,
                MigrateError::Unreadable(tinker_pdf_cos::OpenError::SourceUnavailable(_))
            )
        })
    }),
    ("its annotations as a file has them", |editor, from, _| {
        let exported = export_annotations(&from.editor(), &AnnotationExport::default());
        let put = exported.and_then(|exported| {
            import_annotations(editor, &exported.data, &AnnotationImport::default())
        });
        made(put, |error| {
            matches!(
                error,
                FormDataError::Unreadable(tinker_pdf_cos::OpenError::SourceUnavailable(_))
            )
        })
    }),
    ("a page as a watermark", |editor, from, _| {
        let Some(page) = Artwork::page(from, 1) else {
            return false;
        };
        let watermark = Watermark::new(DATE);
        made(
            watermark.add(editor, WatermarkSource::Artwork(&page)),
            |error| {
                matches!(
                    error,
                    WatermarkError::Unreadable(tinker_pdf_cos::OpenError::SourceUnavailable(_))
                )
            },
        )
    }),
];

/// Each way of copying makes of a document that lacks a part of its file what it makes of
/// the whole one, or nothing; and that once the part has come.
#[test]
fn a_copy_is_whole_or_is_not_made() {
    let (bytes, into) = (a_file_of_parts(), open(&a_file_to_copy_into()));
    let map = |document: &Document| GraftMap::new(document.editor().shared_document());
    for (name, copy) in COPIES {
        let whole = open(&bytes);
        let mut editor = into.editor();
        assert!(copy(&mut editor, &whole, &mut map(&whole)), "{name}");
        let made = saved(&editor);
        rewritten(name, into.cos().bytes(), made.as_slice());

        let mut refused = 0;
        without_each_part(&bytes, &OpenOptions::default(), |document, source| {
            let (mut editor, mut map) = (into.editor(), map(document));
            let lacks = &source.lacks;
            if !copy(&mut editor, document, &mut map) {
                refused += 1;
                assert!(source.has_missed(), "{name}, without {lacks:?}");
                source.come();
                assert!(copy(&mut editor, document, &mut map), "{name}: {lacks:?}");
            }
            assert!(saved(&editor) == made, "{name}, without {lacks:?}");
        });
        assert!(refused > 0, "{name}");
    }
}

/// And one that is not made leaves nothing behind.
#[test]
fn a_copy_that_is_not_made_changes_nothing() {
    let (bytes, into) = (a_file_of_parts(), open(&a_file_to_copy_into()));
    let before = saved(&into.editor());
    rewritten("before", into.cos().bytes(), before.as_slice());
    for (name, copy) in COPIES {
        // The first of two pages is copied, and stays.
        if name == "two pages through a map" {
            continue;
        }
        without_each_part(&bytes, &OpenOptions::default(), |document, source| {
            let mut map = GraftMap::new(document.editor().shared_document());
            let mut editor = into.editor();
            let next = editor.checkpoint();
            if !copy(&mut editor, document, &mut map) {
                assert!(
                    saved(&editor) == before,
                    "{name}, without {:?}",
                    source.lacks
                );
                let at = editor.allocate();
                editor.restore(&next);
                assert_eq!(editor.allocate(), at, "{name} keeps its numbers");
            }
        });
    }
}

/// A picture of a page that an annotation is shown by is made of all of the page, or the
/// annotation is shown as it was.
#[test]
fn a_page_is_drawn_whole_as_an_appearance() {
    let (bytes, into) = (a_file_of_parts(), open(&a_file_to_copy_into()));
    let drawn = |editor: &mut DocumentEditor, square: ObjRef, document: &Document| {
        let page = document.page(0)?;
        let list = page.display_list();
        annotate::set_appearance(editor, square, AppearanceKind::Normal, None, &list).ok()
    };
    let start = || {
        let mut editor = into.editor();
        let square = Annotation::square((20.0, 20.0, 120.0, 90.0));
        let square = annotate::add(&mut editor, 0, &square).expect("it is added");
        (editor, square)
    };
    let (mut editor, square) = start();
    let before = saved(&editor);
    drawn(&mut editor, square, &open(&bytes)).expect("it is drawn");
    let made = saved(&editor);
    rewritten(
        "a page as an appearance",
        into.cos().bytes(),
        made.as_slice(),
    );

    let mut refused = 0;
    without_each_part(&bytes, &OpenOptions::default(), |document, source| {
        let (mut editor, square) = start();
        let lacks = &source.lacks;
        if drawn(&mut editor, square, document).is_none() {
            refused += 1;
            assert!(source.has_missed(), "without {lacks:?}");
            assert!(saved(&editor) == before, "without {lacks:?}");
            source.come();
            drawn(&mut editor, square, document).expect("it has come");
        }
        assert!(saved(&editor) == made, "without {lacks:?}");
    });
    assert!(refused > 0);
}

/// Places both pages of `document` on one that `builder` makes, each asked for until it is
/// there. How often one was not.
fn place(builder: &mut DocumentBuilder, document: &Document, come: &dyn Fn()) -> u32 {
    let source = document.editor().shared_document();
    let mut refused = 0;
    builder.add_page(60.0, 40.0, |page| page.fill_rect(5.0, 5.0, 20.0, 20.0, 0.5));
    for (page, name) in [(0, b"One"), (1, b"Two")] {
        if builder.add_placed_page(name, &source, page).is_none() {
            refused += 1;
            come();
            let size = builder.add_placed_page(name, &source, page);
            size.expect("it has come");
        }
    }
    builder.add_page(500.0, 400.0, |page| {
        page.image(b"One", 10.0, 10.0, 150.0, 100.0);
        page.image(b"Two", 200.0, 10.0, 150.0, 100.0);
    });
    refused
}

/// A page that is placed on one that is built, whether it is written as it is built or at
/// its end, and pages laid out on sheets.
#[test]
fn a_placed_page_is_whole_or_is_not_there() {
    let bytes = a_file_of_parts();
    let built = |document: &Document, come: &dyn Fn()| {
        let mut builder = DocumentBuilder::new();
        let refused = place(&mut builder, document, come);
        let streamed = DocumentBuilder::new().stream_to(Vec::new(), &WriteOptions::default());
        let mut streamed = streamed.expect("nothing takes all of it");
        place(&mut streamed, document, come);
        let streamed = streamed.finish().expect("a vector takes it");
        ([builder.finish(), streamed], refused)
    };
    let (placed, refused) = built(&open(&bytes), &|| panic!("nothing is missing"));
    assert_eq!(refused, 0);
    written_support::authored("two pages placed", placed[0].as_slice());
    written_support::authored("two pages placed as they come", placed[1].as_slice());

    let sheet = |document: &Document| {
        let sheets =
            Grid::n_up(2, tinker_pdf::geometry::PaperSize::A4).sheets(document, &[0, 1])?;
        Ok(saved(&impose(document, &sheets)?))
    };
    let imposed = sheet(&open(&bytes)).unwrap_or_else(|error: ImposeError| panic!("{error}"));
    written_support::authored("two pages on a sheet", imposed.as_slice());

    let mut refused = [0, 0];
    without_each_part(&bytes, &OpenOptions::default(), |document, source| {
        let (made, times) = built(document, &|| source.come());
        assert!(made == placed, "placed, without {:?}", source.lacks);
        refused[0] += times;
    });
    without_each_part(&bytes, &OpenOptions::default(), |document, source| {
        let made = sheet(document).unwrap_or_else(|error| {
            let is_miss = matches!(
                &error,
                ImposeError::Unreadable(OpenError::SourceUnavailable(_))
            );
            assert!(is_miss, "{error:?}, without {:?}", source.lacks);
            refused[1] += 1;
            source.come();
            sheet(document).expect("it has come")
        });
        assert!(made == imposed, "imposed, without {:?}", source.lacks);
    });
    assert!(refused.iter().all(|times| *times > 0), "{refused:?}");
}

/// The page is placed in a document that states what it is to be printed on, and draws in a
/// colour that only the page's own table says the meaning of (8.6.5.6). While that is on its
/// way the page is not refused for the colour; it is once there turns out to be none.
#[test]
fn a_placed_page_is_not_refused_for_what_has_not_arrived() {
    let grey = || ArchivalProfile {
        part: ArchivalPart::Two,
        level: Some(ArchivalLevel::B),
        destination_profile: grey_profile(),
        destination_space: tinker_pdf::DeviceSpace::Gray,
        output_condition: "grey".into(),
        language: None,
    };
    let refused = [ArchivalRefusal::DeviceColour {
        space: tinker_pdf::DeviceSpace::Rgb,
    }];
    for (table, refusals) in [
        ("<< /DefaultRGB [/ICCBased 8 0 R] >>", &[][..]),
        ("<< /DefaultGray [/ICCBased 8 0 R] >>", &refused[..]),
    ] {
        let between = || raw_stream("", &[b' '; 5000]);
        let bytes = raw_pdf(&[
            b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
            b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /Contents 4 0 R \
              /Resources << /ColorSpace 6 0 R >> >>"
                .to_vec(),
            raw_stream("", b"1 0 0 rg 10 10 40 60 re f"),
            between(),
            table.as_bytes().to_vec(),
            between(),
            raw_stream("/N 3", &rgb_profile()),
        ]);
        let mut early = 0;
        without_each_part(&bytes, &OpenOptions::default(), |document, source| {
            let lacks = &source.lacks;
            let from = document.editor().shared_document();
            let mut builder = DocumentBuilder::archival(grey());
            let mut placed = builder.add_placed_page(b"Page", &from, 0);
            if placed.is_none() && source.has_missed() {
                early += 1;
                assert_eq!(builder.refusals(), [], "{table}, without {lacks:?}");
                source.come();
                placed = builder.add_placed_page(b"Page", &from, 0);
            }
            assert_eq!(placed.is_some(), refusals.is_empty(), "{table}: {lacks:?}");
            assert_eq!(builder.refusals(), refusals, "{table}, without {lacks:?}");
        });
        assert!(early > 0, "{table}");
    }
}

/// Holds `edit`, of a document and what may be told of it, to being made of all of it or not
/// at all: without each part of the file in turn it does what it does over all of it, or
/// nothing, and then does that once the part has come. The document made of all of it.
fn holds_within(
    name: &str,
    bytes: &[u8],
    edit: impl Fn(&mut DocumentEditor, &Document) -> bool,
) -> Document {
    let whole = open(bytes);
    let (mut editor, untouched) = (whole.editor(), saved(&whole.editor()));
    rewritten("untouched", bytes, untouched.as_slice());
    assert!(edit(&mut editor, &whole), "{name}");
    let made = saved(&editor);
    let mut refused = 0;
    without_each_part(bytes, &OpenOptions::default(), |document, source| {
        let mut editor = document.editor();
        let lacks = &source.lacks;
        let is_made = edit(&mut editor, document);
        assert!(is_made || source.has_missed(), "{name}, without {lacks:?}");
        source.come();
        if !is_made {
            refused += 1;
            assert!(saved(&editor) == untouched, "{name}, without {lacks:?}");
            assert!(edit(&mut editor, document), "{name}: {lacks:?}");
        }
        assert!(saved(&editor) == made, "{name}, without {lacks:?}");
    });
    assert!(refused > 0, "{name}");
    rewritten(name, bytes, made.as_slice())
}

/// What the first page of a document says.
fn words(document: &Document) -> String {
    document.page(0).expect("a page").text().plain_text()
}

/// A document that is edited before all of it has come has its own objects copied, and
/// another version's comments put on its pages, on the same terms.
#[test]
fn a_copy_within_a_document_that_arrives_is_whole_too() {
    let bytes = a_file_of_parts();
    holds_within("an object of its own", &bytes, |editor, _| {
        let copy = editor.copy_object(&Object::Ref(ObjRef::new(FORM, 0)));
        let named = editor.intern(b"Copied");
        !copy.is_null()
            && editor.update_catalog(|catalog| {
                catalog.insert(named, copy);
            })
    });
    let commented = {
        let mut editor = open(&bytes).editor();
        let square = Annotation::square((20.0, 42.0, 60.0, 58.0));
        annotate::add(&mut editor, 0, &square).expect("it is added");
        saved(&editor)
    };
    rewritten("commented", bytes.as_slice(), commented.as_slice());
    let version = open(&commented);
    let exported = export_annotations(&version.editor(), &AnnotationExport::default());
    let exported = exported.expect("all of it is there").data;
    holds_within("the annotations of a file", &bytes, |editor, _| {
        let how = AnnotationImport {
            known: KnownAnnotations::Replace,
            ..AnnotationImport::default()
        };
        made(import_annotations(editor, &exported, &how), |error| {
            matches!(
                error,
                FormDataError::Unreadable(tinker_pdf_cos::OpenError::SourceUnavailable(_))
            )
        })
    });
    // What is new in it is known where all of the revision before it has come as well.
    let since = AnnotationExport {
        since: Some(1),
        ..AnnotationExport::default()
    };
    let delta = |document: &Document| {
        let exported = export_annotations(&document.editor(), &since)?;
        assert!(exported.removed.is_empty() && exported.left.is_empty());
        Ok(exported.data.to_fdf())
    };
    let whole: Result<Vec<u8>, FormDataError> = delta(&version);
    let mut refused = 0;
    without_each_part(&commented, &OpenOptions::default(), |document, source| {
        match delta(document) {
            Err(FormDataError::Unreadable(tinker_pdf_cos::OpenError::SourceUnavailable(_))) => {
                refused += 1;
            }
            told => assert!(told == whole, "without {:?}", source.lacks),
        }
        source.come();
        assert!(delta(document) == whole, "without {:?}", source.lacks);
    });
    assert!(refused > 0 && whole.is_ok_and(|file| !file.is_empty()));
    holds_within("the comments of another version", &bytes, |editor, _| {
        made(review::migrate(&version, editor), |error| {
            matches!(
                error,
                MigrateError::Unreadable(tinker_pdf_cos::OpenError::SourceUnavailable(_))
            )
        })
    });
}

/// A redaction that has not read all it reads would leave words where nothing says so.
#[test]
fn a_redaction_is_of_all_there_is_or_is_not_made() {
    let bytes = a_file_of_parts();
    assert_eq!(words(&open(&bytes)), "Copied whole\nUnder\n");
    let area = Rect {
        x0: 20.0,
        y0: 40.0,
        x1: 60.0,
        y1: 56.0,
    };
    let redacted = holds_within("a redaction", &bytes, |editor, _| {
        redact::apply(editor, 0, &[Redaction { area, mark: false }]).is_some()
    });
    assert_eq!(words(&redacted), "Copied whole\n");

    let marked = {
        let document = open(&bytes);
        let mut editor = document.editor();
        let mark = Annotation::redact_rect((area.x0, area.y0, area.x1, area.y1));
        annotate::add(&mut editor, 0, &mark).expect("it is added");
        saved(&editor)
    };
    rewritten("marked", bytes.as_slice(), marked.as_slice());
    let applied = holds_within("the marks of a page", &marked, |editor, _| {
        redact::apply_marks(editor, 0, &RedactionOptions::default()).is_some()
    });
    assert_eq!(words(&applied), "Copied whole\n");

    let flat = holds_within("a page as an image", &bytes, |editor, document| {
        made(
            redact::flatten_to_image(document, editor, &[0], 36.0),
            |error| {
                matches!(
                    error,
                    FlattenError::Unreadable(tinker_pdf_cos::OpenError::SourceUnavailable(_))
                )
            },
        )
    });
    assert_eq!(words(&flat), "");
}

/// A save is of the whole file where it is asked for so: a rewrite of one that lacks a part
/// would say null for what is in it, and an update would follow nothing.
#[test]
fn a_save_is_of_the_whole_file_or_is_not_made() {
    let bytes = a_file_of_parts();
    for mode in [WriteMode::Rewrite, WriteMode::Incremental] {
        let options = WriteOptions {
            mode,
            ..WriteOptions::default()
        };
        let edited = |document: &Document| {
            let mut editor = document.editor();
            assert!(editor.rotate_page(0, 90));
            editor
        };
        let made = edited(&open(&bytes)).save(&options);
        rewritten("turned", bytes.as_slice(), made.as_slice());
        let mut short = 0;
        without_each_part(&bytes, &OpenOptions::default(), |document, source| {
            let mut editor = edited(document);
            let mut save = || editor.if_arrived(|editor| editor.save(&options));
            let saved = save().unwrap_or_else(|_| {
                short += 1;
                source.come();
                save().expect("it has come")
            });
            assert!(saved == made, "{mode:?}, without {:?}", source.lacks);
        });
        assert!(short > 0, "{mode:?}");
    }
}

/// Any other edit is made of what is there, which is not what it makes of the whole file; a
/// host has one, or several together, made of that or not at all.
#[test]
fn an_edit_is_made_of_all_there_is_or_not_at_all() {
    let bytes = a_file_of_parts();
    let edit = |editor: &mut DocumentEditor| {
        let grey = RecolourOptions::to(DeviceSpace::Gray);
        recolour::apply(editor, &grey).expect("it is recoloured");
        assert!(editor.rotate_page(1, 90));
    };
    let whole = open(&bytes);
    let mut editor = whole.editor();
    edit(&mut editor);
    let made = saved(&editor);
    let mut others = 0;
    without_each_part(&bytes, &OpenOptions::default(), |document, source| {
        let mut editor = document.editor();
        edit(&mut editor);
        source.come();
        others += u32::from(saved(&editor) != made);
    });
    assert!(others > 0, "every part is one that it does without");

    holds_within("an edit of two operations", &bytes, |editor, _| {
        editor.if_arrived(edit).is_ok()
    });
    // The range is the one that was missing.
    without_each_part(&bytes, &OpenOptions::default(), |document, source| {
        if let Err(SourceMiss { needed }) = document.editor().if_arrived(edit) {
            let lacks = &source.lacks;
            assert!(
                needed.start < lacks.end && lacks.start < needed.end,
                "{needed:?}"
            );
        }
    });
}
