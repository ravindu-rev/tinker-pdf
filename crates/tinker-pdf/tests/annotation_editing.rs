//! Annotations made over an editor (`tinker_pdf::annotate`): ISO 32000-1 12.5.2,
//! 12.5.4 and 12.5.6, and the entries ISO 32000-2 adds to them.
//!
//! A case says one annotation three ways: as the model has it, as the dictionary a
//! file holds, written out from the clause's tables, and as colours of the page,
//! worked out by hand from the tables and from `docs/design/annotation-looks.md`. The
//! page has a ground, and every annotation one opacity for what it strokes, another
//! for what it fills, and a blend mode, so the colour of a point says which of its
//! entries reached it.

mod look_support;
mod render_support;
mod written_support;

use std::collections::BTreeMap;

use look_support::{bytes, curvy_objects, near, page_file, pdf_file, stream_object, Look, Point};
use tinker_pdf::annotate::{self, AnnotateError, Fault};
use tinker_pdf::{
    Action, Annotation, AnnotationAppearance, AnnotationKind, AnnotationPayload, AppearanceKind,
    Bitmap, Border, BorderEffect, Date, DestKind, Destination, DisplayList, Document,
    DocumentBuilder, FileSpec, LayerOptions, Linked, PathSegment, RenderOptions, RichText, Target,
    Turned, Usage,
};
use tinker_pdf_cos::{
    CosDocument, Dict, DocumentEditor, ObjRef, Object, Resolve, WriteMode, WriteOptions,
};

// ---- the page the annotations are on --------------------------------------------

/// The page is this many units wide and high.
const SIDE: f64 = 200.0;

/// Its ground, and the colours of what is put on it: `/C`, `/IC` and a `/DA`'s.
const GROUND: [f64; 3] = [0.4, 0.8, 0.6];
const RED: [f64; 3] = [0.8, 0.2, 0.4];
const BLUE: [f64; 3] = [0.2, 0.4, 1.0];
const TEXT: [f64; 3] = [0.0, 0.4, 0.8];
const BLACK: [f64; 3] = [0.0; 3];
const DA: &str = "/Cv 20 Tf 0 0.4 0.8 rg";

/// What an annotation refers to, each an object of the file.
const GROUP: ObjRef = object(7);
const EMBEDDED: ObjRef = object(8);
const ASSOCIATED: ObjRef = object(9);
const SOUND: ObjRef = object(10);
const NOTE: ObjRef = object(11);
const POPUP: ObjRef = object(12);
const RICH: ObjRef = object(13);
const EXTERNAL: ObjRef = object(14);
const OVERLAY: ObjRef = object(16);
/// The dictionary a case states, which is on no page.
const STATED: ObjRef = object(17);

const fn object(num: u32) -> ObjRef {
    ObjRef { num, gen: 0 }
}

/// A page of the ground with a note and its pop-up on it, which show nothing, the
/// objects above, and the dictionary `stated`.
fn page(stated: &str) -> Vec<u8> {
    let ground = GROUND.map(|part| part.to_string()).join(" ");
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R \
          /AcroForm << /Fields [] /DR << /Font << /Cv 4 0 R >> >> /DA (/Cv 12 Tf 0 g) >> \
          /OCProperties << /OCGs [7 0 R] /D << /Order [7 0 R] >> >> >>"
            .to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {SIDE} {SIDE}] /Resources << >> \
             /Contents 15 0 R /Annots [11 0 R 12 0 R] >>"
        )
        .into_bytes(),
    ];
    objects.extend(curvy_objects());
    objects.extend([
        b"<< /Type /OCG /Name (Comments) >>".to_vec(),
        stream_object("/Type /EmbeddedFile", b"Notes from the field."),
        b"<< /Type /Filespec /F (figures.csv) /UF (figures.csv) >>".to_vec(),
        stream_object("/Type /Sound /R 8000 /B 8", &[0x80; 16]),
        b"<< /Type /Annot /Subtype /Text /Rect [180 180 190 190] /P 3 0 R /Contents (Is it?) >>"
            .to_vec(),
        b"<< /Type /Annot /Subtype /Popup /Rect [140 140 190 190] /P 3 0 R >>".to_vec(),
        stream_object("", b"<body xmlns=\"http://www.w3.org/1999/xhtml\"/>"),
        b"<< /Type /ExData /Subtype /Markup3D /3DA 11 0 R >>".to_vec(),
        stream_object("", format!("{ground} rg 0 0 {SIDE} {SIDE} re f").as_bytes()),
        stream_object(
            "/Type /XObject /Subtype /Form /BBox [0 0 60 40] /Resources << >>",
            b"0.2 0.4 1 rg 0 0 30 40 re f",
        ),
        stated.as_bytes().to_vec(),
    ]);
    pdf_file(&objects)
}

/// `file` with `edit` made to it: added to the end of it, so that every object keeps
/// its number, held as a save of its input is, and opened again.
fn saved<T>(
    what: &str,
    file: Vec<u8>,
    edit: impl FnOnce(&mut DocumentEditor) -> T,
) -> (Document, T) {
    let document = Document::open(file.clone()).expect("the fixture opens");
    let mut editor = document.editor();
    let edited = edit(&mut editor);
    let saved = editor.save(&WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    });
    (written_support::rewritten(what, file, saved), edited)
}

/// Adds `annotation` to the page.
#[track_caller]
fn add(editor: &mut DocumentEditor, what: &str, annotation: &Annotation) -> ObjRef {
    annotate::add(editor, 0, annotation).unwrap_or_else(|error| panic!("{what}: {error}"))
}

fn dictionary_of(editor: &DocumentEditor, of: ObjRef) -> Dict {
    editor
        .get(of)
        .and_then(|object| object.as_dict().cloned())
        .expect("a dictionary")
}

/// What `annotation` looks like, alone on the page.
fn look_of(what: &str, annotation: &Annotation) -> Look {
    let (document, _) = saved(what, page("null"), |editor| add(editor, what, annotation));
    Look::of(&document)
}

/// What `annotation` is shown by: one picture, whatever is done with it, and a
/// redaction that has another by that too, under the pointer (Table 192).
#[track_caller]
fn looks_of(annotation: &Annotation) -> Vec<AnnotationAppearance> {
    let looks = annotation.appearances.iter();
    let looks: Vec<_> = looks.map(|one| (one.kind, one.state.as_deref())).collect();
    let is_redaction = annotation.kind == AnnotationKind::Redact;
    let [normal, rollover] = [AppearanceKind::Normal, AppearanceKind::Rollover];
    assert!(
        looks == [(normal, None)] || is_redaction && looks == [(normal, None), (rollover, None)],
        "{looks:?}"
    );
    annotation.appearances.clone()
}

// ---- what a case says --------------------------------------------------------------

/// What is painted over a point.
#[derive(Clone, Copy, Debug)]
enum Ink {
    /// A stroke, which `dressed` has half there.
    Stroke([f64; 3]),
    /// A fill, which it has a quarter there.
    Fill([f64; 3]),
}
use Ink::{Fill, Stroke};

/// The colour of a point of the page under `inks`, one over another: the appearance's
/// own colour, as far as it is there, multiplied with the ground (11.3.5, 11.4).
fn seen(inks: &[Ink]) -> [f64; 3] {
    let (mut there, mut paint) = (0.0, [0.0; 3]);
    for ink in inks {
        let (colour, opacity) = match *ink {
            Stroke(colour) => (colour, 0.5),
            Fill(colour) => (colour, 0.25),
        };
        there += (1.0 - there) * opacity;
        for (paint, colour) in paint.iter_mut().zip(colour) {
            *paint += (colour - *paint) * opacity;
        }
    }
    [0, 1, 2].map(|part| GROUND[part] * (1.0 - there + paint[part]))
}

struct Case {
    what: &'static str,
    made: Annotation,
    /// Its dictionary, but for [`DRESS`] and for what [`saved`] is to work out.
    states: &'static str,
    /// Points of the page, and what is over each.
    shows: &'static [(Point, &'static [Ink])],
}

/// `annotation` with the entries every markup annotation has (Tables 164 and 170),
/// each something else than what its absence stands for: [`DRESS`].
fn dressed(mut annotation: Annotation) -> Annotation {
    annotation.title = Some("Reviewer".into());
    annotation.unique_name = Some("note-7".into());
    let flags = annotation.flags.with_read_only(true).with_locked(true);
    annotation.flags = flags.with_locked_contents(true);
    let date = |month, day, hour, utc_offset_minutes| Date {
        year: 2026,
        month,
        day,
        hour,
        minute: 30,
        second: 0,
        utc_offset_minutes: Some(utc_offset_minutes),
    };
    assert!(annotation.set_modified(date(1, 31, 9, 60)));
    assert!(annotation.set_created(date(1, 2, 18, 0)));
    annotation.opacity = Some(0.5);
    annotation.fill_opacity = Some(0.25);
    annotation.blend_mode = Some("Multiply".into());
    annotation.optional_content = Some(Linked::Object(GROUP));
    annotation.associated_files = vec![Linked::Object(ASSOCIATED)];
    annotation.language = Some("en-GB".into());
    annotation.struct_parent = Some(3);
    annotation.subject = Some("Figures".into());
    // A text box shows its rich text, and a line as its caption, so that says what their
    // contents do.
    let words = match (&annotation.payload, &annotation.contents) {
        (AnnotationPayload::FreeText { .. } | AnnotationPayload::Line { .. }, Some(contents)) => {
            contents
        }
        _ => "Checked",
    };
    let rich = RichText::Text(format!("<body><p>{words}</p></body>"));
    annotation.rich_text.get_or_insert(rich);
    annotation.in_reply_to = Some(NOTE);
    annotation.reply_type = Some("Group".into());
    annotation.popup = Some(POPUP);
    annotation.external_data = Some(Linked::Object(EXTERNAL));
    annotation.colour = Some(RED.to_vec());
    annotation
}

/// The `/RC` of `annotation`, which is [`dressed`].
fn rich_entry(annotation: &Annotation) -> String {
    match &annotation.rich_text {
        Some(RichText::Text(markup)) => format!("/RC ({markup})"),
        _ => format!("/RC {} 0 R", RICH.num),
    }
}

const DRESS: &str = "/C [0.8 0.2 0.4] /T (Reviewer) /NM (note-7) /F 708 \
    /M (D:20260131093000+01'00') /CreationDate (D:20260102183000Z) /CA 0.5 /ca 0.25 \
    /BM /Multiply /OC 7 0 R /AF [9 0 R] /Lang (en-GB) /StructParent 3 /Subj (Figures) \
    /IRT 11 0 R /RT /Group /Popup 12 0 R /ExData 14 0 R";

fn cloudy(intensity: f64) -> Option<BorderEffect> {
    Some(BorderEffect {
        style: "C".into(),
        intensity,
    })
}

// ---- notes, and what is an icon in its /Rect ------------------------------------

/// Icons are drawn on a square of 24 units of side, two of the page's each here.
const ICON: (f64, f64, f64, f64) = (40.0, 40.0, 88.0, 88.0);

fn notes() -> Vec<Case> {
    let mut note = Annotation::text(ICON, "First line\nand a second");
    note.border = Some(Border::dashed(2.0, &[4.0, 2.0]).with_corner_radii(0.0, 0.0));
    if let AnnotationPayload::Text {
        open,
        icon,
        state,
        state_model,
        ..
    } = &mut note.payload
    {
        *open = true;
        *icon = "Comment".into();
        *state = Some("Accepted".into());
        *state_model = Some("Review".into());
    }

    let mut attachment = Annotation::file_attachment(
        ICON,
        FileSpec {
            name: Some("notes.txt".into()),
            description: Some("Field notes".into()),
            embedded: Some(EMBEDDED),
        },
    );
    attachment.rich_text = Some(RichText::Stream(RICH));
    if let AnnotationPayload::FileAttachment { icon, .. } = &mut attachment.payload {
        *icon = "Graph".into();
    }

    let mut sound = Annotation::sound(ICON, SOUND);
    if let AnnotationPayload::Sound { icon, .. } = &mut sound.payload {
        *icon = "Mic".into();
    }

    let mut stamp = Annotation::stamp((40.0, 40.0, 160.0, 80.0), "Approved");
    stamp.intent = Some("Stamp".into());

    let mut caret = Annotation::caret((10.0, 10.0, 90.0, 90.0));
    if let AnnotationPayload::Caret {
        rect_differences,
        symbol,
        ..
    } = &mut caret.payload
    {
        *rect_differences = Some([10.0; 4]);
        *symbol = "P".into();
    }

    vec![
        // A balloon from (54, 54) to (84, 82) with its tail down to (54, 45), its
        // outline as thick as an outline gets, one and a half.
        Case {
            what: "a note",
            made: note,
            states: "/Subtype /Text /Rect [40 40 88 88] /Contents (First line\\rand a second) \
                     /Border [0 0 2 [4 2]] /Open true /Name /Comment /State (Accepted) \
                     /StateModel (Review)",
            shows: &[
                ((80.1, 78.1), &[Fill(RED)]),
                ((56.1, 52.1), &[Fill(RED)]),
                ((74.1, 53.6), &[Stroke(BLACK)]),
                ((46.1, 48.1), &[]),
                ((86.1, 86.1), &[]),
            ],
        },
        // Bars four units wide from (51, 46) up to 56 and from (71, 46) up to 76,
        // beside an axis at 46.
        Case {
            what: "an attached file",
            made: attachment,
            states: "/Subtype /FileAttachment /Rect [40 40 88 88] /Name /Graph \
                     /FS << /Type /Filespec /F (notes.txt) /UF (notes.txt) /Desc (Field notes) \
                            /EF << /F 8 0 R /UF 8 0 R >> >>",
            shows: &[
                ((55.1, 51.1), &[Fill(RED)]),
                ((75.1, 70.1), &[Fill(RED)]),
                ((46.1, 70.1), &[Stroke(BLACK)]),
                ((55.1, 60.1), &[]),
            ],
        },
        // A capsule from (57, 60) to (71, 84), and a stem along 64 from 52 to 45.
        Case {
            what: "a sound",
            made: sound,
            states: "/Subtype /Sound /Rect [40 40 88 88] /Sound 10 0 R /Name /Mic",
            shows: &[
                ((64.1, 72.1), &[Fill(RED)]),
                ((64.1, 48.1), &[Stroke(BLACK)]),
                ((58.1, 48.1), &[]),
            ],
        },
        // A frame two thick, and a rule two thirds thick four inside it.
        Case {
            what: "a stamp",
            made: stamp,
            states: "/Subtype /Stamp /Rect [40 40 160 80] /Name /Approved /IT /Stamp",
            shows: &[
                ((41.1, 60.1), &[Stroke(RED)]),
                ((44.1, 60.1), &[Stroke(RED)]),
                ((42.9, 60.1), &[]),
                ((38.1, 60.1), &[]),
            ],
        },
        // A caret in (20, 20) to (80, 80), and in that box's upper right quarter a ¶
        // 27 high from (57, 50): its bowl about (62.9, 71.1), a stem from there to
        // 64.6 and the other from 69.6.
        Case {
            what: "a caret",
            made: caret,
            states: "/Subtype /Caret /Rect [10 10 90 90] /RD [10 10 10 10] /Sy /P",
            shows: &[
                ((50.1, 20.6), &[Fill(RED)]),
                ((40.6, 25.6), &[Fill(RED)]),
                ((50.1, 18.1), &[]),
                ((59.9, 71.1), &[Fill(RED)]),
                ((63.7, 55.1), &[Fill(RED)]),
                ((67.1, 55.1), &[]),
            ],
        },
        // A cube with its near corner at (64, 68), over a line along 45.
        Case {
            what: "a projection",
            made: Annotation::projection(ICON),
            states: "/Subtype /Projection /Rect [40 40 88 88]",
            shows: &[
                ((64.1, 76.1), &[Fill(RED)]),
                ((64.1, 45.1), &[Stroke(BLACK)]),
                ((64.1, 49.1), &[]),
            ],
        },
    ]
}

// ---- free text ----------------------------------------------------------------------

fn text_boxes() -> Vec<Case> {
    let mut text_box = Annotation::free_text((20.0, 60.0, 180.0, 140.0), "AA", DA);
    text_box.intent = Some("FreeText".into());
    text_box.border = Some(Border::solid(6.0));
    if let AnnotationPayload::FreeText {
        quadding,
        default_style,
        rect_differences,
        ..
    } = &mut text_box.payload
    {
        *quadding = 2;
        *default_style = Some("font: 20pt Curvy".into());
        *rect_differences = Some([10.0, 8.0, 20.0, 12.0]);
    }

    let mut in_a_cloud = Annotation::free_text((40.0, 40.0, 160.0, 120.0), "A", DA);
    in_a_cloud.border = Some(Border::solid(1.0));
    if let AnnotationPayload::FreeText { border_effect, .. } = &mut in_a_cloud.payload {
        *border_effect = cloudy(1.0);
    }

    let line = [(30.0, 40.0), (60.0, 90.0), (100.0, 120.0)];
    let mut callout = Annotation::callout((100.0, 100.0, 180.0, 140.0), "A", DA, &line);
    callout.border = Some(Border::solid(4.0));
    if let AnnotationPayload::FreeText { line_ending, .. } = &mut callout.payload {
        *line_ending = "Square".into();
    }

    vec![
        // The box is (30, 72) to (160, 132) and its text from 38 to 152, on a baseline
        // 17 below 124: the second A starts at 152 less its 12.8.
        Case {
            what: "a text box",
            made: text_box,
            states: "/Subtype /FreeText /Rect [20 60 180 140] /Contents (AA) /IT /FreeText \
                     /BS << /W 6 /S /S >> /DA (/Cv 20 Tf 0 0.4 0.8 rg) /Q 2 \
                     /DS (font: 20pt Curvy) /RD [10 8 20 12]",
            shows: &[
                ((31.6, 100.1), &[Fill(RED), Stroke(TEXT)]),
                ((100.1, 80.1), &[Fill(RED)]),
                ((141.1, 109.1), &[Fill(RED), Fill(TEXT)]),
                ((40.1, 109.1), &[Fill(RED)]),
                ((25.1, 100.1), &[]),
                ((170.1, 100.1), &[]),
            ],
        },
        // Scallops of radius 5 about points five and a half inside the box, 6.9 apart
        // up its side: one about (45.5, 80), and nothing at the edge between two.
        Case {
            what: "a text box in a cloud",
            made: in_a_cloud,
            states: "/Subtype /FreeText /Rect [40 40 160 120] /Contents (A) \
                     /BS << /W 1 /S /S >> /BE << /S /C /I 1 >> \
                     /DA (/Cv 20 Tf 0 0.4 0.8 rg)",
            shows: &[
                ((41.4, 80.1), &[Fill(RED)]),
                ((100.1, 60.1), &[Fill(RED)]),
                ((40.9, 76.6), &[]),
            ],
        },
        // The line's ending is a square of 24 about (30, 40), its border four wide.
        // The text is from 106, on a baseline 17 below 134.
        Case {
            what: "a callout",
            made: callout,
            states: "/Subtype /FreeText /Contents (A) /IT /FreeTextCallout \
                     /BS << /W 4 /S /S >> /DA (/Cv 20 Tf 0 0.4 0.8 rg) \
                     /CL [30 40 60 90 100 120] /LE /Square",
            shows: &[
                ((45.1, 65.1), &[Stroke(TEXT)]),
                ((80.1, 105.1), &[Stroke(TEXT)]),
                ((17.1, 40.1), &[Stroke(TEXT)]),
                ((24.1, 32.1), &[]),
                ((101.1, 135.1), &[Fill(RED), Stroke(TEXT)]),
                ((150.1, 115.1), &[Fill(RED)]),
                ((107.9, 119.1), &[Fill(RED), Fill(TEXT)]),
                ((90.1, 135.1), &[]),
            ],
        },
        // Nothing round the text, which starts two in, 17 below two under the top.
        Case {
            what: "a typewriter's text",
            made: Annotation::typewriter((20.0, 60.0, 180.0, 140.0), "A", DA),
            states: "/Subtype /FreeText /Rect [20 60 180 140] /Contents (A) \
                     /IT /FreeTextTypeWriter /DA (/Cv 20 Tf 0 0.4 0.8 rg)",
            shows: &[
                ((20.1, 100.1), &[Fill(RED)]),
                ((23.9, 123.1), &[Fill(RED), Fill(TEXT)]),
                ((18.1, 100.1), &[]),
            ],
        },
    ]
}

// ---- lines and shapes ------------------------------------------------------------------

fn lines() -> Vec<Case> {
    let mut line = Annotation::line((40.0, 60.0), (160.0, 60.0));
    line.contents = Some("A".into());
    line.intent = Some("LineDimension".into());
    line.border = Some(Border::solid(4.0));
    if let AnnotationPayload::Line {
        endings,
        interior_colour,
        leader_length,
        leader_extension,
        leader_offset,
        caption,
        caption_position,
        caption_offset,
        ..
    } = &mut line.payload
    {
        *endings = ("Square".into(), "ClosedArrow".into());
        *interior_colour = Some(BLUE.to_vec());
        *leader_length = -30.0;
        *leader_extension = 6.0;
        *leader_offset = 4.0;
        *caption = true;
        *caption_position = "Top".into();
        *caption_offset = Some((10.0, 5.0));
    }

    let mut open = Annotation::polyline(&[(40.0, 40.0), (100.0, 120.0), (160.0, 40.0)]);
    open.intent = Some("PolyLineDimension".into());
    open.border = Some(Border::solid(4.0));
    if let AnnotationPayload::Polygon {
        endings,
        interior_colour,
        ..
    } = &mut open.payload
    {
        *endings = ("Circle".into(), "OpenArrow".into());
        *interior_colour = Some(BLUE.to_vec());
    }

    let mut ink = Annotation::ink(&[
        vec![(10.0, 20.0), (50.0, 60.0), (90.0, 20.0)],
        vec![(10.0, 80.0), (90.0, 80.0)],
    ]);
    ink.border = Some(Border::solid(6.0));

    let mut curve = Annotation::ink(&[vec![(20.0, 20.0), (100.0, 20.0)]]);
    curve.border = Some(Border::solid(6.0));
    if let AnnotationPayload::Ink { path, .. } = &mut curve.payload {
        *path = vec![
            PathSegment::MoveTo { x: 20.0, y: 20.0 },
            PathSegment::CurveTo {
                x1: 20.0,
                y1: 100.0,
                x2: 100.0,
                y2: 100.0,
                x3: 100.0,
                y3: 20.0,
            },
        ];
    }

    vec![
        // Four and thirty above its points, along 94, between leaders from 64 to 100;
        // a square of 24 about its start, and an arrowhead back from (160, 94) to 136.
        // Its caption is 5.76 long about 110, two and a quarter and five above 96.
        Case {
            what: "a line",
            made: line,
            states: "/Subtype /Line /L [40 60 160 60] /Contents (A) /IT /LineDimension \
                     /BS << /W 4 /S /S >> /LE [/Square /ClosedArrow] /IC [0.2 0.4 1] \
                     /LL -30 /LLE 6 /LLO 4 /Cap true /CP /Top /CO [10 5]",
            shows: &[
                ((70.1, 93.1), &[Stroke(RED)]),
                ((40.1, 70.1), &[Stroke(RED)]),
                ((160.1, 70.1), &[Stroke(RED)]),
                ((160.1, 98.6), &[Stroke(RED)]),
                ((33.1, 87.1), &[Fill(BLUE)]),
                ((141.1, 101.1), &[Fill(BLUE)]),
                ((108.1, 104.3), &[Fill(RED)]),
                ((40.1, 62.1), &[]),
                ((160.1, 101.6), &[]),
                ((100.1, 60.1), &[]),
                ((98.1, 104.3), &[]),
            ],
        },
        // A circle of radius 12 at its start, and an arrow's two sides at its end,
        // 24 long at thirty degrees from the way back along the line.
        Case {
            what: "a polyline",
            made: open,
            states: "/Subtype /PolyLine /Vertices [40 40 100 120 160 40] \
                     /IT /PolyLineDimension /BS << /W 4 /S /S >> /LE [/Circle /OpenArrow] \
                     /IC [0.2 0.4 1]",
            shows: &[
                ((70.1, 80.1), &[Stroke(RED)]),
                ((33.1, 37.1), &[Fill(BLUE)]),
                ((149.1, 44.6), &[Stroke(RED)]),
                ((158.6, 51.9), &[Stroke(RED)]),
                ((144.3, 52.4), &[]),
                ((100.1, 70.1), &[]),
            ],
        },
        Case {
            what: "a scrawl",
            made: ink,
            states: "/Subtype /Ink /InkList [[10 20 50 60 90 20] [10 80 90 80]] \
                     /BS << /W 6 /S /S >>",
            shows: &[
                ((30.6, 40.6), &[Stroke(RED)]),
                ((50.1, 80.1), &[Stroke(RED)]),
                ((8.1, 80.1), &[Stroke(RED)]),
                ((50.1, 50.1), &[]),
            ],
        },
        // The middle of the curve is (60, 80); the line of the other list is not drawn.
        Case {
            what: "a scrawl along curves",
            made: curve,
            states: "/Subtype /Ink /InkList [[20 20 100 20]] /BS << /W 6 /S /S >> \
                     /Path [[20 20] [20 100 100 100 100 20]]",
            shows: &[((60.1, 80.1), &[Stroke(RED)]), ((60.1, 20.1), &[])],
        },
    ]
}

/// The payload of a square or a circle with these entries.
fn shaped(
    mut shape: Annotation,
    effect: Option<BorderEffect>,
    inside: Option<[f64; 4]>,
) -> Annotation {
    if let AnnotationPayload::Shape {
        interior_colour,
        border_effect,
        rect_differences,
        ..
    } = &mut shape.payload
    {
        *interior_colour = Some(BLUE.to_vec());
        *border_effect = effect;
        *rect_differences = inside;
    }
    shape
}

fn shapes() -> Vec<Case> {
    const BOX: (f64, f64, f64, f64) = (40.0, 40.0, 160.0, 120.0);
    const DARK: [f64; 3] = [0.1, 0.2, 0.5];

    let mut dashed = shaped(Annotation::square(BOX), None, Some([10.0, 10.0, 20.0, 5.0]));
    dashed.border = Some(Border::dashed(8.0, &[10.0, 6.0]));
    let mut underlined = shaped(Annotation::square(BOX), None, None);
    underlined.border = Some(Border::styled(8.0, "U"));
    let mut rounded = shaped(Annotation::square(BOX), None, None);
    rounded.border = Some(Border::solid(4.0).with_corner_radii(20.0, 10.0));
    let mut in_a_cloud = shaped(Annotation::square(BOX), cloudy(1.0), None);
    in_a_cloud.border = Some(Border::solid(1.0));
    let mut circle = shaped(Annotation::circle(BOX), None, None);
    circle.border = Some(Border::styled(6.0, "I"));

    let filled = |mut polygon: Annotation, intent: &str, effect: Option<BorderEffect>| {
        polygon.intent = Some(intent.into());
        if let AnnotationPayload::Polygon {
            interior_colour,
            border_effect,
            ..
        } = &mut polygon.payload
        {
            *interior_colour = Some(BLUE.to_vec());
            *border_effect = effect;
        }
        polygon
    };
    let triangle = [(40.0, 40.0), (160.0, 40.0), (100.0, 140.0)];
    let mut triangle = filled(Annotation::polygon(&triangle), "PolygonDimension", None);
    triangle.border = Some(Border::solid(4.0));
    let square = [(50.0, 50.0), (150.0, 50.0), (150.0, 130.0), (50.0, 130.0)];
    let mut cloud = filled(Annotation::polygon(&square), "PolygonCloud", cloudy(2.0));
    cloud.border = Some(Border::solid(1.0));
    let mut arch = filled(
        Annotation::polygon(&[(10.0, 10.0), (20.0, 10.0), (20.0, 20.0)]),
        "PolygonDimension",
        None,
    );
    arch.border = Some(Border::solid(4.0));
    if let AnnotationPayload::Polygon { path, .. } = &mut arch.payload {
        *path = vec![
            PathSegment::MoveTo { x: 40.0, y: 40.0 },
            PathSegment::LineTo { x: 160.0, y: 40.0 },
            PathSegment::CurveTo {
                x1: 160.0,
                y1: 120.0,
                x2: 40.0,
                y2: 120.0,
                x3: 40.0,
                y3: 40.0,
            },
        ];
    }

    vec![
        // In (50, 45) to (140, 110): the border's outer half is outside the fill, and
        // ten on, six off from (54, 49).
        Case {
            what: "a dashed square",
            made: dashed,
            states: "/Subtype /Square /Rect [40 40 160 120] /RD [10 10 20 5] /IC [0.2 0.4 1] \
                     /BS << /W 8 /S /D /D [10 6] >>",
            shows: &[
                ((59.1, 47.1), &[Stroke(RED)]),
                ((67.1, 47.1), &[]),
                ((100.1, 80.1), &[Fill(BLUE)]),
                ((45.1, 80.1), &[]),
                ((150.1, 80.1), &[]),
            ],
        },
        Case {
            what: "an underlined square",
            made: underlined,
            states: "/Subtype /Square /Rect [40 40 160 120] /IC [0.2 0.4 1] \
                     /BS << /W 8 /S /U >>",
            shows: &[
                ((100.1, 44.1), &[Fill(BLUE), Stroke(RED)]),
                ((40.1, 100.1), &[Fill(BLUE)]),
                ((100.1, 38.1), &[]),
            ],
        },
        Case {
            what: "a rounded square",
            made: rounded,
            states: "/Subtype /Square /Rect [40 40 160 120] /IC [0.2 0.4 1] \
                     /Border [20 10 4]",
            shows: &[
                ((40.6, 80.1), &[Stroke(RED)]),
                ((100.1, 80.1), &[Fill(BLUE)]),
                ((41.1, 41.1), &[]),
            ],
        },
        // As the text box in a cloud is.
        Case {
            what: "a square in a cloud",
            made: in_a_cloud,
            states: "/Subtype /Square /Rect [40 40 160 120] /IC [0.2 0.4 1] \
                     /BS << /W 1 /S /S >> /BE << /S /C /I 1 >>",
            shows: &[((41.4, 80.1), &[Fill(BLUE)]), ((40.9, 76.6), &[])],
        },
        // An inset one: the border six wide, and inside it on the left as much again
        // in the fill's colour half way to black.
        Case {
            what: "a circle",
            made: circle,
            states: "/Subtype /Circle /Rect [40 40 160 120] /IC [0.2 0.4 1] \
                     /BS << /W 6 /S /I >>",
            shows: &[
                ((41.1, 80.1), &[Stroke(RED)]),
                ((48.9, 80.1), &[Fill(BLUE), Stroke(DARK)]),
                ((100.1, 80.1), &[Fill(BLUE)]),
                ((45.1, 45.1), &[]),
            ],
        },
        Case {
            what: "a polygon",
            made: triangle,
            states: "/Subtype /Polygon /Vertices [40 40 160 40 100 140] /IT /PolygonDimension \
                     /IC [0.2 0.4 1] /BS << /W 4 /S /S >>",
            shows: &[
                ((100.1, 70.1), &[Fill(BLUE)]),
                ((100.1, 39.1), &[Stroke(RED)]),
                ((45.1, 120.1), &[]),
            ],
        },
        // Scallops of radius 10 about its corners and between them, 13.33 apart up its
        // side: one about (50, 90), and nothing as far out between two.
        Case {
            what: "a polygon in a cloud",
            made: cloud,
            states: "/Subtype /Polygon /Vertices [50 50 150 50 150 130 50 130] \
                     /IT /PolygonCloud /IC [0.2 0.4 1] /BS << /W 1 /S /S >> \
                     /BE << /S /C /I 2 >>",
            shows: &[
                ((41.1, 90.1), &[Fill(BLUE)]),
                ((41.1, 96.7), &[]),
                ((100.1, 90.1), &[Fill(BLUE)]),
            ],
        },
        // The top of the curve is (100, 100); the vertices beside it are not drawn.
        Case {
            what: "a polygon of curves",
            made: arch,
            states: "/Subtype /Polygon /Vertices [10 10 20 10 20 20] /IT /PolygonDimension \
                     /Path [[40 40] [160 40] [160 120 40 120 40 40]] \
                     /IC [0.2 0.4 1] /BS << /W 4 /S /S >>",
            shows: &[
                ((100.1, 95.1), &[Fill(BLUE)]),
                ((100.1, 101.1), &[Stroke(RED)]),
                ((100.1, 104.1), &[]),
                ((17.1, 12.1), &[]),
            ],
        },
    ]
}

// ---- marks on text ----------------------------------------------------------------------

/// Two runs of text, one over the other.
const RUNS: [[f64; 8]; 2] = [
    [40.0, 120.0, 100.0, 120.0, 40.0, 100.0, 100.0, 100.0],
    [40.0, 80.0, 160.0, 80.0, 40.0, 60.0, 160.0, 60.0],
];

fn marks() -> Vec<Case> {
    let mut redaction = Annotation::redact(&RUNS);
    if let AnnotationPayload::Redact {
        interior_colour,
        overlay_text,
        repeat,
        default_appearance,
        quadding,
        ..
    } = &mut redaction.payload
    {
        *interior_colour = Some(BLUE.to_vec());
        *overlay_text = Some("A".into());
        *repeat = true;
        *default_appearance = Some("/Cv 10 Tf 0 0.4 0.8 rg".into());
        *quadding = 1;
    }
    let mut covered = Annotation::redact_rect((40.0, 40.0, 100.0, 80.0));
    if let AnnotationPayload::Redact { overlay, .. } = &mut covered.payload {
        *overlay = Some(Linked::Object(OVERLAY));
    }

    vec![
        Case {
            what: "a highlight",
            made: Annotation::highlight(&RUNS),
            states: "/Subtype /Highlight \
                     /QuadPoints [40 120 100 120 40 100 100 100 40 80 160 80 40 60 160 60]",
            shows: &[
                ((70.1, 110.1), &[Fill(RED)]),
                ((150.1, 70.1), &[Fill(RED)]),
                ((130.1, 110.1), &[]),
                ((70.1, 90.1), &[]),
            ],
        },
        // Six hundredths of the way up, seven thick; and forty-two hundredths.
        Case {
            what: "an underline",
            made: Annotation::underline(&[[20.0, 90.0, 80.0, 90.0, 20.0, 40.0, 80.0, 40.0]]),
            states: "/Subtype /Underline /QuadPoints [20 90 80 90 20 40 80 40]",
            shows: &[
                ((50.1, 43.1), &[Stroke(RED)]),
                ((50.1, 61.1), &[]),
                ((50.1, 38.1), &[]),
            ],
        },
        Case {
            what: "a strike-out",
            made: Annotation::strike_out(&[[20.0, 90.0, 80.0, 90.0, 20.0, 40.0, 80.0, 40.0]]),
            states: "/Subtype /StrikeOut /QuadPoints [20 90 80 90 20 40 80 40]",
            shows: &[
                ((50.1, 61.1), &[Stroke(RED)]),
                ((50.1, 43.1), &[]),
                ((82.1, 61.1), &[]),
            ],
        },
        // Teeth twenty apart, up from the foot at 30 to a crest at 20.
        Case {
            what: "a jagged underline",
            made: Annotation::squiggly(&[[10.0, 80.0, 90.0, 80.0, 10.0, 20.0, 90.0, 20.0]]),
            states: "/Subtype /Squiggly /QuadPoints [10 80 90 80 10 20 90 20]",
            shows: &[
                ((20.1, 30.6), &[Stroke(RED)]),
                ((30.1, 22.6), &[Stroke(RED)]),
                ((20.1, 22.6), &[]),
                ((30.1, 30.6), &[]),
            ],
        },
        // Each region outlined just inside its edges, and crossed.
        Case {
            what: "a redaction",
            made: redaction,
            states: "/Subtype /Redact \
                     /QuadPoints [40 120 100 120 40 100 100 100 40 80 160 80 40 60 160 60] \
                     /IC [0.2 0.4 1] /OverlayText (A) /Repeat true \
                     /DA (/Cv 10 Tf 0 0.4 0.8 rg) /Q 1",
            shows: &[
                ((40.6, 110.1), &[Stroke(RED)]),
                ((159.4, 70.1), &[Stroke(RED)]),
                ((70.1, 104.1), &[]),
                ((130.1, 110.1), &[]),
            ],
        },
        Case {
            what: "a redacted rectangle",
            made: covered,
            states: "/Subtype /Redact /Rect [40 40 100 80] /RO 16 0 R",
            shows: &[((40.6, 60.1), &[Stroke(RED)]), ((70.1, 44.1), &[])],
        },
    ]
}

// ---- the exit test ---------------------------------------------------------------------------

/// **Every markup annotation is made with every entry its tables give it** (12.5.2,
/// 12.5.6.2 and the subtype's own): what is written is the dictionary the case states,
/// entry by entry; it is read back as it was made, over the editor, from the saved
/// file, and as a copy of it made from what was read; and it is drawn where, in the
/// colours and through the page's ground as each entry says.
///
/// One its own points place is given the `/Rect` that holds what is drawn: nothing is
/// cut off, and it is a unit larger on every side.
#[test]
fn every_subtype_writes_reads_and_draws() {
    let cases = [notes(), text_boxes(), lines(), shapes(), marks()];
    for case in cases.into_iter().flatten() {
        let Case {
            what,
            made,
            states,
            shows,
        } = case;
        let made = dressed(made);
        let is_placed = made.rect == (0.0, 0.0, 0.0, 0.0);
        let is_callout = made.intent.as_deref() == Some("FreeTextCallout");
        let rich = rich_entry(&made);
        let file = page(&format!(
            "<< /Type /Annot /P 3 0 R {states} {rich} {DRESS} >>"
        ));
        let (document, (added, read, again)) = saved(what, file, |editor| {
            let added = add(editor, what, &made);
            let read = annotate::read(editor, added).expect("it is there");
            // What was read, made again, without the window, which is the first one's.
            let mut copy = read.clone();
            copy.popup = None;
            let copy = annotate::add(editor, 0, &copy)
                .unwrap_or_else(|error| panic!("{what}, again: {error}"));
            let again = annotate::read(editor, copy).expect("it is there");
            // One is enough to look at.
            list_on_the_page(editor, &[NOTE, POPUP, added]);
            (added, read, again)
        });

        // As it was made, with what was worked out for it.
        let mut want = made.clone();
        want.reference = Some(added);
        want.has_appearance = true;
        want.appearances = looks_of(&read);
        want.contents = want.contents.map(|text| text.replace('\n', "\r"));
        if is_placed || is_callout {
            want.rect = read.rect;
        }
        if let AnnotationPayload::FreeText {
            rect_differences, ..
        } = &mut want.payload
        {
            if is_callout {
                *rect_differences = Some(around(read.rect, made.rect));
            }
        }
        assert_eq!(read, want, "{what}: over the editor");
        let page = document.page(0).expect("the page");
        let listed = page.annotations();
        assert_eq!(listed.last(), Some(&want), "{what}: from the file");
        (want.reference, want.popup) = (again.reference, None);
        want.appearances = looks_of(&again);
        assert_eq!(again, want, "{what}: a copy");

        // As it is stated.
        let cos = document.cos();
        let dictionary = |of: ObjRef| {
            let object = cos.get(of).expect("an object");
            object.as_dict().cloned().expect("a dictionary")
        };
        let mut worked_out = vec!["AP"];
        if is_placed || is_callout {
            worked_out.push("Rect");
        }
        if is_callout {
            worked_out.push("RD");
        }
        assert_states(
            what,
            cos,
            &dictionary(STATED),
            &dictionary(added),
            &worked_out,
        );

        // As it is drawn.
        let look = Look::of(&document);
        for (at, inks) in shows {
            let (got, want) = (look.at(at.0, at.1), bytes(seen(inks)));
            assert!(
                near(got, want, 2),
                "{what}: {at:?} is {got:?}, and {inks:?} is {want:?}"
            );
        }
        let off = RenderOptions {
            layers: LayerOptions {
                overrides: vec![(GROUP, false)],
                ..LayerOptions::default()
            },
            ..RenderOptions::default()
        };
        let bare = page.render(&off);
        let is_bare = |pixel: &[u8]| pixel[..3] == bytes(GROUND);
        assert!(
            bare.data.chunks_exact(bare.components()).all(is_bare),
            "{what}: its group is off"
        );
        if is_placed {
            let mut wide = made.clone();
            wide.rect = (0.0, 0.0, SIDE, SIDE);
            let wide = look_of(what, &wide);
            assert!(
                look.bitmap.data == wide.bitmap.data,
                "{what}: it is cut off"
            );
            let drawn = look.drawn_in([0.0, 0.0, SIDE, SIDE], bytes(GROUND));
            let [mut x0, mut y0, mut x1, mut y1] = drawn.expect("something is drawn");
            // What it is about is held too: a line's two points, where its leader lines
            // start past them, and the text a mark is on.
            let about = match &made.payload {
                AnnotationPayload::Line { line, .. } => {
                    line.iter().flat_map(|(from, to)| [*from, *to]).collect()
                }
                AnnotationPayload::TextMarkup { quads, .. } => quads
                    .iter()
                    .flat_map(|q| [(q[0], q[1]), (q[2], q[3]), (q[4], q[5]), (q[6], q[7])])
                    .collect(),
                _ => Vec::new(),
            };
            for (x, y) in about {
                (x0, y0) = (x0.min(x), y0.min(y));
                (x1, y1) = (x1.max(x), y1.max(y));
            }
            let spare = around(read.rect, (x0, y0, x1, y1));
            assert!(
                spare.iter().all(|side| (0.7..=1.4).contains(side)),
                "{what}: {spare:?} is spare in {:?}",
                read.rect
            );
        }
    }
}

// ---- what an edit says ----------------------------------------------------------------------

/// One annotation of a file and a change to it.
struct Edit {
    what: &'static str,
    /// The annotation the file has.
    from: Annotation,
    change: fn(&mut Annotation),
    /// Its dictionary then, but for [`DRESS`] and for what is worked out.
    states: &'static str,
    /// Points of the page then, and what is over each: of an annotation that stands
    /// turned, as they are before it is.
    shows: &'static [(Point, &'static [Ink])],
    /// The angle it is turned by, and the point about which.
    turned: Option<(f64, Point)>,
}

/// An [`Edit`] of a line, a polygon, ink, and marks on text.
fn edits_of_points() -> Vec<Edit> {
    let solid = |mut annotation: Annotation, width| {
        annotation.border = Some(Border::solid(width));
        annotation
    };
    let filled = |mut polygon: Annotation| {
        if let AnnotationPayload::Polygon {
            interior_colour, ..
        } = &mut polygon.payload
        {
            *interior_colour = Some(BLUE.to_vec());
        }
        solid(polygon, 4.0)
    };
    let triangle = [(40.0, 40.0), (160.0, 40.0), (100.0, 140.0)];
    let oblong = [(40.0, 40.0), (160.0, 40.0), (160.0, 140.0), (40.0, 140.0)];
    let hill = || vec![(10.0, 20.0), (50.0, 60.0), (90.0, 20.0)];
    let rule = || vec![(10.0, 80.0), (90.0, 80.0)];
    let line = || solid(Annotation::line((40.0, 60.0), (160.0, 60.0)), 4.0);
    let mut curved = solid(Annotation::ink(&[vec![(20.0, 20.0), (100.0, 20.0)]]), 6.0);
    curved.path_mut().expect("ink has one").extend([
        PathSegment::MoveTo { x: 20.0, y: 20.0 },
        PathSegment::LineTo { x: 60.0, y: 80.0 },
    ]);
    let region = Annotation::redact_rect((40.0, 40.0, 100.0, 80.0));
    let still = None;

    vec![
        // The triangle's place, and the corners it did not go to.
        Edit {
            what: "a polygon with a corner more",
            from: filled(Annotation::polygon(&triangle)),
            change: |a| {
                let vertices = a.vertices_mut().expect("a polygon has them");
                vertices.pop();
                vertices.extend([(160.0, 140.0), (40.0, 140.0)]);
            },
            states: "/Subtype /Polygon /Vertices [40 40 160 40 160 140 40 140] \
                     /IC [0.2 0.4 1] /BS << /W 4 /S /S >>",
            shows: &[
                ((100.1, 70.1), &[Fill(BLUE)]),
                ((50.1, 130.1), &[Fill(BLUE)]),
                ((100.1, 140.9), &[Stroke(RED)]),
                ((38.9, 90.1), &[Stroke(RED)]),
            ],
            turned: still,
        },
        Edit {
            what: "a polygon with a corner less",
            from: filled(Annotation::polygon(&oblong)),
            change: |a| {
                let vertices = a.vertices_mut().expect("a polygon has them");
                vertices.pop();
                vertices[2].0 = 100.0;
            },
            states: "/Subtype /Polygon /Vertices [40 40 160 40 100 140] \
                     /IC [0.2 0.4 1] /BS << /W 4 /S /S >>",
            shows: &[
                ((100.1, 70.1), &[Fill(BLUE)]),
                ((100.1, 39.1), &[Stroke(RED)]),
                ((50.1, 130.1), &[]),
                ((38.9, 90.1), &[]),
            ],
            turned: still,
        },
        Edit {
            what: "a scrawl with a stroke more",
            from: solid(Annotation::ink(&[hill()]), 6.0),
            change: |a| {
                let strokes = a.strokes_mut().expect("ink has them");
                strokes.push(vec![(10.0, 80.0), (90.0, 80.0)]);
            },
            states: "/Subtype /Ink /InkList [[10 20 50 60 90 20] [10 80 90 80]] \
                     /BS << /W 6 /S /S >>",
            shows: &[
                ((30.6, 40.6), &[Stroke(RED)]),
                ((50.1, 80.1), &[Stroke(RED)]),
                ((50.1, 50.1), &[]),
            ],
            turned: still,
        },
        Edit {
            what: "a scrawl drawn over",
            from: solid(Annotation::ink(&[hill(), rule()]), 6.0),
            change: |a| {
                let strokes = a.strokes_mut().expect("ink has them");
                strokes.clear();
                strokes.push(vec![(50.0, 150.0), (150.0, 150.0)]);
            },
            states: "/Subtype /Ink /InkList [[50 150 150 150]] /BS << /W 6 /S /S >>",
            shows: &[
                ((100.1, 150.1), &[Stroke(RED)]),
                ((30.6, 40.6), &[]),
                ((50.1, 80.1), &[]),
            ],
            turned: still,
        },
        Edit {
            what: "a scrawl whose curves are cleared",
            from: curved.clone(),
            change: |a| a.path_mut().expect("ink has one").clear(),
            states: "/Subtype /Ink /InkList [[20 20 100 20]] /BS << /W 6 /S /S >>",
            shows: &[((60.1, 20.1), &[Stroke(RED)]), ((40.1, 50.1), &[])],
            turned: still,
        },
        // The middle of the curve is (60, 80).
        Edit {
            what: "a scrawl given another curve",
            from: curved,
            change: |a| {
                let path = a.path_mut().expect("ink has one");
                path[1] = PathSegment::CurveTo {
                    x1: 20.0,
                    y1: 100.0,
                    x2: 100.0,
                    y2: 100.0,
                    x3: 100.0,
                    y3: 20.0,
                };
            },
            states: "/Subtype /Ink /InkList [[20 20 100 20]] /BS << /W 6 /S /S >> \
                     /Path [[20 20] [20 100 100 100 100 20]]",
            shows: &[((60.1, 80.1), &[Stroke(RED)]), ((40.1, 50.1), &[])],
            turned: still,
        },
        Edit {
            what: "a highlight of a run more",
            from: Annotation::highlight(&RUNS[..1]),
            change: |a| a.quads_mut().expect("a markup has them").push(RUNS[1]),
            states: "/Subtype /Highlight \
                     /QuadPoints [40 120 100 120 40 100 100 100 40 80 160 80 40 60 160 60]",
            shows: &[
                ((70.1, 110.1), &[Fill(RED)]),
                ((150.1, 70.1), &[Fill(RED)]),
                ((130.1, 110.1), &[]),
            ],
            turned: still,
        },
        Edit {
            what: "a highlight of a run less",
            from: Annotation::highlight(&RUNS),
            change: |a| {
                a.quads_mut().expect("a markup has them").remove(0);
            },
            states: "/Subtype /Highlight /QuadPoints [40 80 160 80 40 60 160 60]",
            shows: &[((70.1, 110.1), &[]), ((150.1, 70.1), &[Fill(RED)])],
            turned: still,
        },
        Edit {
            what: "a redaction of a rectangle instead",
            from: Annotation::redact(&RUNS),
            change: |a| {
                a.quads_mut().expect("a redaction has them").clear();
                a.rect = (40.0, 40.0, 100.0, 80.0);
            },
            states: "/Subtype /Redact /Rect [40 40 100 80]",
            shows: &[
                ((40.6, 60.1), &[Stroke(RED)]),
                ((70.1, 44.1), &[]),
                ((40.6, 110.1), &[]),
            ],
            turned: still,
        },
        // A square of 24 about its start, and an arrowhead back from its end to 136.
        Edit {
            what: "a line given endings",
            from: line(),
            change: |a| {
                let endings = a.endings_mut().expect("a line has them");
                *endings = ("Square".into(), "ClosedArrow".into());
                a.intent = Some("LineArrow".into());
            },
            states: "/Subtype /Line /L [40 60 160 60] /IT /LineArrow \
                     /BS << /W 4 /S /S >> /LE [/Square /ClosedArrow]",
            shows: &[
                ((100.1, 60.1), &[Stroke(RED)]),
                ((27.1, 60.1), &[Stroke(RED)]),
                ((33.1, 53.1), &[]),
                ((141.1, 65.1), &[]),
            ],
            turned: still,
        },
        Edit {
            what: "a line without its endings",
            from: {
                let mut line = line();
                *line.endings_mut().expect("a line has them") = ("Square".into(), "Butt".into());
                line
            },
            change: |a| {
                let endings = a.endings_mut().expect("a line has them");
                *endings = ("None".into(), "None".into());
            },
            states: "/Subtype /Line /L [40 60 160 60] /BS << /W 4 /S /S >>",
            shows: &[
                ((100.1, 60.1), &[Stroke(RED)]),
                ((27.1, 60.1), &[]),
                ((160.1, 68.1), &[]),
            ],
            turned: still,
        },
        Edit {
            what: "a line turned",
            from: line(),
            change: |a| assert!(a.turn(90.0)),
            states: "/Subtype /Line /L [100 0 100 120] /BS << /W 4 /S /S >>",
            shows: &[
                ((70.1, 60.1), &[Stroke(RED)]),
                ((150.1, 60.1), &[Stroke(RED)]),
                ((70.1, 63.1), &[]),
            ],
            turned: Some((90.0, (100.0, 60.0))),
        },
        Edit {
            what: "a polygon moved",
            from: filled(Annotation::polygon(&triangle)),
            change: |a| a.move_by(-20.0, 50.0),
            states: "/Subtype /Polygon /Vertices [20 90 140 90 80 190] \
                     /IC [0.2 0.4 1] /BS << /W 4 /S /S >>",
            shows: &[
                ((80.1, 120.1), &[Fill(BLUE)]),
                ((80.1, 89.1), &[Stroke(RED)]),
                ((100.1, 39.1), &[]),
            ],
            turned: still,
        },
        Edit {
            what: "a redacted rectangle turned",
            from: region,
            change: |a| assert!(a.turn(90.0)),
            states: "/Subtype /Redact /QuadPoints [50 30 50 90 90 30 90 90]",
            shows: &[
                ((40.6, 60.1), &[Stroke(RED)]),
                ((70.1, 44.1), &[]),
                ((70.1, 38.1), &[]),
            ],
            turned: Some((90.0, (70.0, 60.0))),
        },
    ]
}

/// The edit that gives a turned annotation a rectangle and leaves its box to be worked
/// out, and that box.
const IN_ANOTHER_RECTANGLE: &str = "a turned stamp in another rectangle";
const IN_IT: (f64, f64, f64, f64) = (-40.0, 70.0, 140.0, 130.0);

/// An [`Edit`] of what its `/Rect` places.
fn edits_of_boxes() -> Vec<Edit> {
    let bordered = |mut annotation: Annotation, border: Border| {
        annotation.border = Some(border);
        annotation
    };
    let stamp = || Annotation::stamp((40.0, 40.0, 160.0, 80.0), "Approved");
    let square = || shaped(Annotation::square((40.0, 40.0, 160.0, 120.0)), None, None);
    let text_box = |rect| bordered(Annotation::free_text(rect, "A", DA), Border::solid(4.0));
    let callout = |rect, line: &[Point], ending: &str| {
        let mut callout = bordered(Annotation::callout(rect, "A", DA, line), Border::solid(4.0));
        if let AnnotationPayload::FreeText { line_ending, .. } = &mut callout.payload {
            *line_ending = ending.into();
        }
        callout
    };
    let quarter = {
        let mut stamp = stamp();
        assert!(stamp.turn(90.0));
        stamp
    };
    let still = None;

    vec![
        // The same box with a border, a unit wide where none is stated.
        Edit {
            what: "a typewriter's text put in a box",
            from: Annotation::typewriter((20.0, 60.0, 180.0, 140.0), "A", DA),
            change: |a| a.intent = Some("FreeText".into()),
            states: "/Subtype /FreeText /Rect [20 60 180 140] /Contents (A) /IT /FreeText \
                     /DA (/Cv 20 Tf 0 0.4 0.8 rg)",
            shows: &[
                ((20.6, 100.1), &[Fill(RED), Stroke(TEXT)]),
                ((24.9, 122.1), &[Fill(RED), Fill(TEXT)]),
                ((100.1, 80.1), &[Fill(RED)]),
            ],
            turned: still,
        },
        // As the callout that is made is.
        Edit {
            what: "a text box given a callout",
            from: text_box((100.0, 100.0, 180.0, 140.0)),
            change: |a| {
                let callout = a.callout_mut().expect("a text box can have one");
                callout.extend([(30.0, 40.0), (60.0, 90.0), (100.0, 120.0)]);
                a.intent = Some("FreeTextCallout".into());
            },
            states: "/Subtype /FreeText /Contents (A) /IT /FreeTextCallout \
                     /BS << /W 4 /S /S >> /DA (/Cv 20 Tf 0 0.4 0.8 rg) \
                     /CL [30 40 60 90 100 120]",
            shows: &[
                ((45.1, 65.1), &[Stroke(TEXT)]),
                ((80.1, 105.1), &[Stroke(TEXT)]),
                ((101.1, 135.1), &[Fill(RED), Stroke(TEXT)]),
                ((107.9, 119.1), &[Fill(RED), Fill(TEXT)]),
                ((90.1, 135.1), &[]),
            ],
            turned: still,
        },
        Edit {
            what: "a callout without its line",
            from: callout(
                (100.0, 100.0, 180.0, 140.0),
                &[(30.0, 40.0), (60.0, 90.0), (100.0, 120.0)],
                "None",
            ),
            change: |a| {
                a.callout_mut().expect("a callout has one").clear();
                a.intent = None;
            },
            states: "/Subtype /FreeText /Rect [100 100 180 140] /Contents (A) \
                     /RD [0 0 0 0] /BS << /W 4 /S /S >> /DA (/Cv 20 Tf 0 0.4 0.8 rg)",
            shows: &[
                ((45.1, 65.1), &[]),
                ((80.1, 105.1), &[]),
                ((101.1, 135.1), &[Fill(RED), Stroke(TEXT)]),
                ((107.9, 119.1), &[Fill(RED), Fill(TEXT)]),
            ],
            turned: still,
        },
        // A border inside its edges, four wide, and the text two in from that.
        Edit {
            what: "a text box turned",
            from: text_box((60.0, 80.0, 140.0, 120.0)),
            change: |a| assert!(a.turn(30.0)),
            states: "/Subtype /FreeText /Contents (A) \
                     /BS << /W 4 /S /S >> /DA (/Cv 20 Tf 0 0.4 0.8 rg)",
            shows: &[
                ((62.1, 100.1), &[Fill(RED), Stroke(TEXT)]),
                ((137.9, 100.1), &[Fill(RED), Stroke(TEXT)]),
                ((120.1, 90.1), &[Fill(RED)]),
                ((68.1, 99.4), &[Fill(RED), Fill(TEXT)]),
                ((58.1, 100.1), &[]),
                ((100.1, 122.1), &[]),
            ],
            turned: Some((30.0, (100.0, 100.0))),
        },
        // The line goes up from a square of 24 about (80, 70) and across to the box.
        Edit {
            what: "a callout turned",
            from: callout(
                (100.0, 100.0, 160.0, 140.0),
                &[(80.0, 70.0), (80.0, 120.0), (100.0, 120.0)],
                "Square",
            ),
            change: |a| {
                // About the middle of the box its text is in.
                assert!(a.turn_about(90.0, (130.0, 120.0)));
            },
            states: "/Subtype /FreeText /Contents (A) /IT /FreeTextCallout \
                     /BS << /W 4 /S /S >> /DA (/Cv 20 Tf 0 0.4 0.8 rg) \
                     /CL [180 70 130 70 130 90] /LE /Square",
            shows: &[
                ((80.6, 95.1), &[Stroke(TEXT)]),
                ((90.1, 120.6), &[Stroke(TEXT)]),
                ((67.1, 70.1), &[Stroke(TEXT)]),
                ((74.1, 62.1), &[]),
                ((101.1, 135.1), &[Fill(RED), Stroke(TEXT)]),
                ((140.1, 110.1), &[Fill(RED)]),
                ((107.9, 119.1), &[Fill(RED), Fill(TEXT)]),
                ((90.1, 135.1), &[]),
            ],
            turned: Some((90.0, (130.0, 120.0))),
        },
        Edit {
            what: "a stamp turned",
            from: stamp(),
            change: |a| assert!(a.turn(90.0)),
            states: "/Subtype /Stamp /Rect [80 0 120 120] /Name /Approved",
            shows: &[
                ((41.1, 60.1), &[Stroke(RED)]),
                ((44.1, 60.1), &[Stroke(RED)]),
                ((42.9, 60.1), &[]),
                ((60.1, 81.9), &[]),
            ],
            turned: Some((90.0, (100.0, 60.0))),
        },
        Edit {
            what: "a stamp turned further",
            from: quarter.clone(),
            change: |a| assert!(a.turn(50.0)),
            states: "/Subtype /Stamp /Name /Approved",
            shows: &[
                ((41.1, 60.1), &[Stroke(RED)]),
                ((158.9, 60.1), &[Stroke(RED)]),
                ((60.1, 81.9), &[]),
            ],
            turned: Some((140.0, (100.0, 60.0))),
        },
        Edit {
            what: "a stamp turned back",
            from: quarter.clone(),
            change: |a| assert!(a.turn(-90.0)),
            states: "/Subtype /Stamp /Rect [40 40 160 80] /Name /Approved",
            shows: &[
                ((41.1, 60.1), &[Stroke(RED)]),
                ((42.9, 60.1), &[]),
                ((100.1, 1.1), &[]),
            ],
            turned: still,
        },
        // Half as large again, with everything of it.
        Edit {
            what: IN_ANOTHER_RECTANGLE,
            from: quarter.clone(),
            change: |a| a.rect = (20.0, 10.0, 80.0, 190.0),
            states: "/Subtype /Stamp /Rect [20 10 80 190] /Name /Approved",
            shows: &[
                ((-38.4, 100.1), &[Stroke(RED)]),
                ((-33.9, 100.1), &[Stroke(RED)]),
                ((-35.6, 100.1), &[]),
                ((60.1, 131.9), &[]),
            ],
            turned: Some((90.0, (50.0, 100.0))),
        },
        Edit {
            what: "a turned stamp moved",
            from: quarter,
            change: |a| a.move_by(-30.0, 40.0),
            states: "/Subtype /Stamp /Rect [50 40 90 160] /Name /Approved",
            shows: &[
                ((11.1, 100.1), &[Stroke(RED)]),
                ((14.1, 100.1), &[Stroke(RED)]),
                ((12.9, 100.1), &[]),
            ],
            turned: Some((90.0, (70.0, 100.0))),
        },
        // In (50, 45) to (140, 110), its border half inside the fill's edge.
        Edit {
            what: "a square turned with what is round it",
            from: bordered(
                shaped(
                    Annotation::square((40.0, 40.0, 160.0, 120.0)),
                    None,
                    Some([10.0, 10.0, 20.0, 5.0]),
                ),
                Border::solid(8.0),
            ),
            change: |a| assert!(a.turn(90.0)),
            states: "/Subtype /Square /Rect [60 20 140 140] /RD [10 20 5 10] \
                     /IC [0.2 0.4 1] /BS << /W 8 /S /S >>",
            shows: &[
                ((51.1, 80.1), &[Stroke(RED)]),
                ((100.1, 80.1), &[Fill(BLUE)]),
                ((45.1, 80.1), &[]),
                ((150.1, 80.1), &[]),
            ],
            turned: Some((90.0, (100.0, 80.0))),
        },
        Edit {
            what: "a square whose corners are rounded",
            from: bordered(square(), Border::solid(4.0)),
            change: |a| {
                let border = a.border.take().expect("it has one");
                a.border = Some(border.with_corner_radii(20.0, 10.0));
            },
            states: "/Subtype /Square /Rect [40 40 160 120] /IC [0.2 0.4 1] \
                     /Border [20 10 4]",
            shows: &[
                ((40.6, 80.1), &[Stroke(RED)]),
                ((100.1, 80.1), &[Fill(BLUE)]),
                ((41.1, 41.1), &[]),
            ],
            turned: still,
        },
        Edit {
            what: "a square whose corners are square again",
            from: bordered(square(), Border::solid(4.0).with_corner_radii(20.0, 10.0)),
            change: |a| a.border = Some(Border::styled(8.0, "U")),
            states: "/Subtype /Square /Rect [40 40 160 120] /IC [0.2 0.4 1] \
                     /BS << /W 8 /S /U >>",
            shows: &[
                ((100.1, 44.1), &[Fill(BLUE), Stroke(RED)]),
                ((40.1, 100.1), &[Fill(BLUE)]),
            ],
            turned: still,
        },
    ]
}

/// What an edit of a saved annotation came to.
struct Edited {
    /// The file it was saved to.
    document: Document,
    reference: ObjRef,
    /// The annotation as it was asked for, and as it then read over the editor.
    asked: Annotation,
    read: Annotation,
}

/// Saves `from` on the page, and in the next save `change` made to it.
fn edited(what: &str, file: Vec<u8>, from: &Annotation, change: fn(&mut Annotation)) -> Edited {
    let (first, reference) = saved(what, file, |editor| add(editor, what, from));
    let file = first.cos().bytes().to_vec();
    let (document, (asked, read)) = saved(what, file, |editor| {
        let mut asked = annotate::read(editor, reference).expect("it is there");
        change(&mut asked);
        annotate::update(editor, reference, &asked)
            .unwrap_or_else(|error| panic!("{what}: {error}"));
        let read = annotate::read(editor, reference).expect("it is there");
        (asked, read)
    });
    Edited {
        document,
        reference,
        asked,
        read,
    }
}

/// `one` with the angle, the box and the rectangle of `other`, where they are the same
/// but for the last of the decimals a turned appearance is written to.
fn standing_as(one: &Annotation, other: &Annotation) -> Annotation {
    let mut same = one.clone();
    let near = |a: f64, b: f64| (a - b).abs() < 2e-5;
    let alike = |(a, b, c, d): (f64, f64, f64, f64), (e, f, g, h): (f64, f64, f64, f64)| {
        near(a, e) && near(b, f) && near(c, g) && near(d, h)
    };
    if let (Some(one), Some(other)) = (one.turned, other.turned) {
        if near(one.degrees, other.degrees) && alike(one.rect, other.rect) {
            same.turned = Some(other);
        }
    }
    if alike(one.rect, other.rect) {
        same.rect = other.rect;
    }
    same
}

/// `at` turned about a point.
fn turned_about(at: Point, (degrees, about): (f64, Point)) -> Point {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let (across, up) = (at.0 - about.0, at.1 - about.1);
    (
        about.0 + across * cos - up * sin,
        about.1 + across * sin + up * cos,
    )
}

/// **Each edit re-reads as it was written and draws as the edited dictionary says**: of
/// an annotation that a file has, its points added, changed and cleared, its endings, its
/// intent, how it is turned, where it is, its border, the blend mode it is painted in and
/// the group it is in. The dictionary is the one the case states, entry by entry, and
/// what is drawn is what an annotation made so is drawn as.
#[test]
fn geometry_and_looks_edit() {
    for case in edits_of_points().into_iter().chain(edits_of_boxes()) {
        let Edit {
            what,
            from,
            change,
            states,
            shows,
            turned,
        } = case;
        let from = dressed(from);
        let rich = rich_entry(&from);
        let file = page(&format!(
            "<< /Type /Annot /P 3 0 R {states} {rich} {DRESS} >>"
        ));
        let Edited {
            document,
            reference,
            mut asked,
            read,
        } = edited(what, file, &from, change);
        if let Some(turned) = asked
            .turned
            .as_mut()
            .filter(|_| what == IN_ANOTHER_RECTANGLE)
        {
            turned.rect = IN_IT;
        }

        // As it was asked for, with the rectangle that was worked out for it.
        let is_stated = states.contains("/Rect");
        let mut want = standing_as(&asked, &read);
        want.appearances = looks_of(&read);
        let is_callout = states.contains("/CL") || asked.rect != read.rect;
        if !is_stated {
            want.rect = read.rect;
        }
        if let AnnotationPayload::FreeText {
            rect_differences, ..
        } = &mut want.payload
        {
            if let AnnotationPayload::FreeText {
                rect_differences: worked_out,
                ..
            } = &read.payload
            {
                if is_callout {
                    *rect_differences = *worked_out;
                    want.rect = read.rect;
                }
            }
        }
        assert_eq!(read, want, "{what}: over the editor");
        let listed = document.page(0).expect("the page").annotations();
        let last = listed.last().expect("it is listed");
        assert_eq!(standing_as(last, &read), read, "{what}: from the file");

        // As it is stated.
        let cos = document.cos();
        let dictionary = |of: ObjRef| {
            let object = cos.get(of).expect("an object");
            object.as_dict().cloned().expect("a dictionary")
        };
        let mut worked_out = vec!["AP"];
        if !is_stated {
            worked_out.push("Rect");
        }
        if states.contains("/CL") {
            worked_out.push("RD");
        }
        let stated = dictionary(STATED);
        assert_states(what, cos, &stated, &dictionary(reference), &worked_out);

        // As it is drawn, which is as one that is made so.
        let look = Look::of(&document);
        for (at, inks) in shows {
            let (x, y) = turned.map_or(*at, |turned| turned_about(*at, turned));
            let (got, want) = (look.at(x, y), bytes(seen(inks)));
            assert!(
                near(got, want, 2),
                "{what}: {at:?} is {got:?}, and {inks:?} is {want:?}"
            );
        }
        let made = look_of(what, &read);
        assert!(look.bitmap.data == made.bitmap.data, "{what}: made anew");
    }

    // The ground under a quarter of blue and under half of red, in each mode: half of
    // what a mode that is not Normal makes of the two is in their place.
    let mut square = shaped(Annotation::square((40.0, 40.0, 160.0, 120.0)), None, None);
    square.border = Some(Border::solid(8.0));
    let square = dressed(square);
    let through = |blend: fn(f64, f64) -> f64, colour: [f64; 3], opacity: f64| {
        let of = |part: usize| {
            let ground = GROUND[part];
            ground + (blend(ground, colour[part]) - ground) * opacity
        };
        bytes([0, 1, 2].map(of))
    };
    type Blended = (&'static str, fn(&mut Annotation), fn(f64, f64) -> f64);
    let modes: [Blended; 3] = [
        ("Normal", |a| a.blend_mode = None, |_, source| source),
        (
            "Screen",
            |a| a.blend_mode = Some("Screen".into()),
            |ground, source| ground + source - ground * source,
        ),
        ("Darken", |a| a.blend_mode = Some("Darken".into()), f64::min),
    ];
    let off = RenderOptions {
        layers: LayerOptions {
            overrides: vec![(GROUP, false)],
            ..LayerOptions::default()
        },
        ..RenderOptions::default()
    };
    let is_bare = |document: &Document| {
        let bare = document.page(0).expect("the page").render(&off);
        let is_ground = |pixel: &[u8]| pixel[..3] == bytes(GROUND);
        bare.data.chunks_exact(bare.components()).all(is_ground)
    };
    for (mode, change, blend) in modes {
        let changed = edited(mode, page("null"), &square, change);
        assert_eq!(changed.read, changed.asked, "{mode}");
        let look = Look::of(&changed.document);
        let (inside, border) = (look.at(100.1, 80.1), look.at(42.1, 80.1));
        let blue = through(blend, BLUE, 0.25);
        assert!(near(inside, blue, 2), "{mode}: {inside:?} is not {blue:?}");
        let red = through(blend, RED, 0.5);
        assert!(near(border, red, 2), "{mode}: {border:?} is not {red:?}");
        assert!(is_bare(&changed.document), "{mode}: its group is off");
    }

    // Out of its group it is drawn whether that is on or not, and in one it is not.
    let what = "a square out of its group";
    let changed = edited(what, page("null"), &square, |a| a.optional_content = None);
    assert_eq!(changed.read, changed.asked, "{what}");
    assert!(!is_bare(&changed.document), "{what}");
    let mut outside = square.clone();
    outside.optional_content = None;
    let what = "a square put in a group";
    let changed = edited(what, page("null"), &outside, |a| {
        a.optional_content = Some(Linked::Object(GROUP));
    });
    assert_eq!(changed.read, changed.asked, "{what}");
    assert!(is_bare(&changed.document), "{what}");
}

/// **An annotation is in a layer that its document lists, or in none** (8.11.4.2): a
/// group left off that list is refused by an annotation that is added and by one that
/// is changed, and one that names such a group already keeps it through a change that
/// says nothing of it.
#[test]
fn an_annotation_is_in_no_layer_that_is_not_listed() {
    let document = Document::open(page("<< /Type /OCG /Name (Unlisted) >>")).expect("it opens");
    let mut editor = document.editor();
    let in_layer = |layer: ObjRef| {
        let mut square = Annotation::square((10.0, 10.0, 50.0, 40.0));
        square.optional_content = Some(Linked::Object(layer));
        square
    };
    let refused = AnnotateError::Invalid {
        key: "OC",
        fault: Fault::NotAllowed,
    };
    let added = annotate::add(&mut editor, 0, &in_layer(STATED));
    assert_eq!(added, Err(refused.clone()));
    assert!(!editor.is_dirty(), "nothing was written");

    let at = add(&mut editor, "in a layer", &in_layer(GROUP));
    let mut square = annotate::read(&editor, at).expect("a square");
    square.optional_content = Some(Linked::Object(STATED));
    assert_eq!(annotate::update(&mut editor, at, &square), Err(refused));

    let mut dict = dictionary_of(&editor, at);
    dict.insert(editor.intern(b"OC"), Object::Ref(STATED));
    editor.put_stated(at, Object::Dict(dict));
    let mut square = annotate::read(&editor, at).expect("a square");
    square.title = Some("An editor".into());
    annotate::update(&mut editor, at, &square).expect("its title alone is new");
    let after = annotate::read(&editor, at).expect("a square");
    assert_eq!(after.optional_content, Some(Linked::Object(STATED)));
    assert_eq!(after.title, square.title);
}

/// **What a table does not allow is refused by its entry's key**, with what is wrong
/// with it, and the document is then as it was: a number out of its range or a count of
/// them, a name no table lists, an entry another needs, a reference to nothing or to
/// something else, and what was named and not read.
#[test]
fn what_a_table_does_not_allow_is_refused() {
    use Fault::{Elsewhere, Missing, NotAllowed, NotFinite, OutOfRange, Unread};
    let square = || Annotation::square((10.0, 10.0, 50.0, 40.0));
    let with = |mut made: Annotation, change: fn(&mut Annotation)| {
        change(&mut made);
        made
    };
    let of_square = |change: fn(&mut Annotation)| with(square(), change);
    let border = |border: Border| {
        let mut made = square();
        made.border = Some(border);
        made
    };
    let effect = |style: &str, intensity: f64| {
        let style = style.into();
        shaped(square(), Some(BorderEffect { style, intensity }), None)
    };
    let text =
        |change: fn(&mut Annotation)| with(Annotation::text((10.0, 10.0, 30.0, 30.0), "A"), change);
    let text_box = |change: fn(&mut Annotation)| {
        with(
            Annotation::free_text((10.0, 10.0, 90.0, 40.0), "A", DA),
            change,
        )
    };
    let line =
        |change: fn(&mut Annotation)| with(Annotation::line((10.0, 10.0), (90.0, 10.0)), change);
    let corners = [(10.0, 10.0), (90.0, 10.0), (50.0, 60.0)];
    let polygon = |change: fn(&mut Annotation)| with(Annotation::polygon(&corners), change);
    let polyline = |change: fn(&mut Annotation)| with(Annotation::polyline(&corners), change);
    let redaction = |change: fn(&mut Annotation)| with(Annotation::redact(&RUNS), change);
    let file = |name: Option<&str>, embedded: Option<ObjRef>| {
        let name = name.map(str::to_owned);
        let description = None;
        Annotation::file_attachment(
            (10.0, 10.0, 30.0, 30.0),
            FileSpec {
                name,
                description,
                embedded,
            },
        )
    };
    let nowhere = object(99);

    let refused = [
        ("Rect", Missing, text(|a| a.rect = (0.0, 0.0, 0.0, 0.0))),
        (
            "Rect",
            OutOfRange,
            text(|a| a.rect = (10.0, 10.0, 10.0, 30.0)),
        ),
        ("Rect", NotFinite, text(|a| a.rect.2 = f64::INFINITY)),
        ("CA", OutOfRange, of_square(|a| a.opacity = Some(1.5))),
        ("CA", NotFinite, of_square(|a| a.opacity = Some(f64::NAN))),
        ("ca", OutOfRange, of_square(|a| a.fill_opacity = Some(-0.5))),
        (
            "BM",
            NotAllowed,
            of_square(|a| a.blend_mode = Some("Sideways".into())),
        ),
        (
            "C",
            OutOfRange,
            of_square(|a| a.colour = Some(vec![0.5, 0.5])),
        ),
        ("C", OutOfRange, of_square(|a| a.colour = Some(vec![2.0]))),
        ("BS", OutOfRange, border(Border::solid(-1.0))),
        ("BS", NotFinite, border(Border::solid(f64::NAN))),
        ("BS", NotAllowed, border(Border::styled(1.0, "Wavy"))),
        ("BS", OutOfRange, border(Border::dashed(1.0, &[0.0, 0.0]))),
        ("BS", OutOfRange, border(Border::dashed(1.0, &[3.0, -1.0]))),
        (
            "Border",
            NotAllowed,
            border(Border::styled(1.0, "B").with_corner_radii(5.0, 5.0)),
        ),
        (
            "Border",
            OutOfRange,
            border(Border::solid(1.0).with_corner_radii(-5.0, 5.0)),
        ),
        ("BE", NotAllowed, effect("Stormy", 1.0)),
        ("BE", OutOfRange, effect("C", 3.0)),
        (
            "RD",
            OutOfRange,
            shaped(square(), None, Some([20.0, 0.0, 20.0, 0.0])),
        ),
        (
            "RD",
            OutOfRange,
            shaped(square(), None, Some([-1.0, 0.0, 0.0, 0.0])),
        ),
        (
            "OC",
            NotAllowed,
            of_square(|a| a.optional_content = Some(Linked::Object(NOTE))),
        ),
        (
            "OC",
            Unread,
            of_square(|a| a.optional_content = Some(Linked::Direct)),
        ),
        (
            "StructParent",
            OutOfRange,
            of_square(|a| a.struct_parent = Some(-1)),
        ),
        (
            "CreationDate",
            NotAllowed,
            of_square(|a| a.created = Some("today".into())),
        ),
        (
            "IRT",
            Missing,
            of_square(|a| a.reply_type = Some("R".into())),
        ),
        (
            "RT",
            NotAllowed,
            of_square(|a| {
                a.in_reply_to = Some(NOTE);
                a.reply_type = Some("Answer".into());
            }),
        ),
        ("Parent", NotAllowed, of_square(|a| a.parent = Some(NOTE))),
        (
            "IT",
            NotAllowed,
            of_square(|a| a.intent = Some(String::new())),
        ),
        ("IRT", Missing, {
            let mut made = square();
            made.in_reply_to = Some(nowhere);
            made
        }),
        (
            "StateModel",
            Missing,
            text(|a| {
                if let AnnotationPayload::Text { state, .. } = &mut a.payload {
                    *state = Some("Marked".into());
                }
            }),
        ),
        (
            "State",
            NotAllowed,
            text(|a| {
                if let AnnotationPayload::Text {
                    state, state_model, ..
                } = &mut a.payload
                {
                    *state = Some("Marked".into());
                    *state_model = Some("Review".into());
                }
            }),
        ),
        (
            "DA",
            Missing,
            text_box(|a| {
                if let AnnotationPayload::FreeText {
                    default_appearance, ..
                } = &mut a.payload
                {
                    *default_appearance = None;
                }
            }),
        ),
        (
            "Q",
            OutOfRange,
            text_box(|a| {
                if let AnnotationPayload::FreeText { quadding, .. } = &mut a.payload {
                    *quadding = 3;
                }
            }),
        ),
        (
            "CL",
            OutOfRange,
            text_box(|a| {
                if let AnnotationPayload::FreeText { callout, .. } = &mut a.payload {
                    *callout = vec![(1.0, 1.0)];
                }
            }),
        ),
        (
            "L",
            Missing,
            line(|a| {
                if let AnnotationPayload::Line { line, .. } = &mut a.payload {
                    *line = None;
                }
            }),
        ),
        (
            "LE",
            NotAllowed,
            line(|a| {
                if let AnnotationPayload::Line { endings, .. } = &mut a.payload {
                    endings.1 = "Feather".into();
                }
            }),
        ),
        (
            "LLE",
            OutOfRange,
            line(|a| {
                if let AnnotationPayload::Line {
                    leader_extension, ..
                } = &mut a.payload
                {
                    *leader_extension = -4.0;
                }
            }),
        ),
        (
            "CP",
            NotAllowed,
            line(|a| {
                if let AnnotationPayload::Line {
                    caption_position, ..
                } = &mut a.payload
                {
                    *caption_position = "Under".into();
                }
            }),
        ),
        (
            "CO",
            Unread,
            line(|a| {
                if let AnnotationPayload::Line { caption_offset, .. } = &mut a.payload {
                    *caption_offset = None;
                }
            }),
        ),
        (
            "LE",
            NotAllowed,
            polygon(|a| {
                if let AnnotationPayload::Polygon { endings, .. } = &mut a.payload {
                    endings.0 = "Circle".into();
                }
            }),
        ),
        (
            "BE",
            NotAllowed,
            polyline(|a| {
                if let AnnotationPayload::Polygon { border_effect, .. } = &mut a.payload {
                    *border_effect = cloudy(1.0);
                }
            }),
        ),
        (
            "Vertices",
            Missing,
            polygon(|a| {
                if let AnnotationPayload::Polygon { vertices, .. } = &mut a.payload {
                    vertices.clear();
                }
            }),
        ),
        (
            "Path",
            NotAllowed,
            polygon(|a| {
                if let AnnotationPayload::Polygon { path, .. } = &mut a.payload {
                    *path = vec![
                        PathSegment::LineTo { x: 1.0, y: 1.0 },
                        PathSegment::LineTo { x: 9.0, y: 1.0 },
                    ];
                }
            }),
        ),
        (
            "Path",
            OutOfRange,
            polygon(|a| {
                if let AnnotationPayload::Polygon { path, .. } = &mut a.payload {
                    *path = vec![PathSegment::MoveTo { x: 1.0, y: 1.0 }];
                }
            }),
        ),
        ("QuadPoints", Missing, Annotation::highlight(&[])),
        (
            "Sy",
            NotAllowed,
            with(Annotation::caret((10.0, 10.0, 30.0, 30.0)), |a| {
                if let AnnotationPayload::Caret { symbol, .. } = &mut a.payload {
                    *symbol = "Q".into();
                }
            }),
        ),
        (
            "Name",
            NotAllowed,
            with(Annotation::stamp((10.0, 10.0, 90.0, 40.0), "Sold"), |a| {
                a.intent = Some("StampImage".into());
            }),
        ),
        ("InkList", Missing, Annotation::ink(&[])),
        ("InkList", OutOfRange, Annotation::ink(&[Vec::new()])),
        ("FS", Missing, file(None, Some(EMBEDDED))),
        ("FS", Missing, file(Some("a.txt"), None)),
        ("FS", Missing, file(Some("a.txt"), Some(nowhere))),
        ("FS", NotAllowed, file(Some("a.txt"), Some(NOTE))),
        (
            "Sound",
            NotAllowed,
            Annotation::sound((10.0, 10.0, 30.0, 30.0), NOTE),
        ),
        (
            "IC",
            OutOfRange,
            redaction(|a| {
                if let AnnotationPayload::Redact {
                    interior_colour, ..
                } = &mut a.payload
                {
                    *interior_colour = Some(vec![0.5]);
                }
            }),
        ),
        (
            "DA",
            Missing,
            redaction(|a| {
                if let AnnotationPayload::Redact { overlay_text, .. } = &mut a.payload {
                    *overlay_text = Some("A".into());
                }
            }),
        ),
    ];
    let document = Document::open(page("null")).expect("the fixture opens");
    let mut editor = document.editor();
    for (key, fault, made) in refused {
        let answer = annotate::add(&mut editor, 0, &made);
        assert_eq!(
            answer,
            Err(AnnotateError::Invalid { key, fault }),
            "{made:?}"
        );
        assert!(!editor.is_dirty(), "/{key}: nothing is written");
    }

    // A pop-up's text is its parent's, and is shown as the pop-up's own when read.
    let mut popup = annotate::read(&editor, POPUP).expect("the pop-up");
    popup.parent = Some(NOTE);
    popup.contents = Some("Another's".into());
    let answer = annotate::add(&mut editor, 0, &popup);
    let key = "Contents";
    let fault = Elsewhere;
    assert_eq!(answer, Err(AnnotateError::Invalid { key, fault }));

    assert_eq!(
        annotate::add(&mut editor, 1, &square()),
        Err(AnnotateError::NoPage)
    );
    let mut cut = square();
    cut.incomplete = true;
    assert_eq!(
        annotate::add(&mut editor, 0, &cut),
        Err(AnnotateError::Incomplete)
    );
    let mut other = square();
    other.payload = Annotation::line((1.0, 1.0), (9.0, 9.0)).payload;
    assert_eq!(
        annotate::add(&mut editor, 0, &other),
        Err(AnnotateError::Payload)
    );
    assert!(!editor.is_dirty(), "nothing is written");
}

/// **An edit says what it changes and nothing else**: an entry no table has, one that is
/// wrong, a number as the file spells it, what a border's own dictionary has besides, and
/// the picture somebody drew stay as they stand, and so does an annotation that is only
/// read and written.
#[test]
fn what_an_edit_says_nothing_of_stays_as_it_stands() {
    let stated = "<< /Type /Annot /Subtype /Square /Rect [40.50 40 160 120] /P 3 0 R \
         /CA 1.5 /C [0.80 0.2 0.4 0.1 0.1] /M (yesterday) /BM [/Multiply] /RC 13 0 R \
         /BS << /W 2 /S /S /VendorDash [1 2] >> /RD [1 1 1] /Border [0 0 9] \
         /VendorNote [1 (two) /Three] /T (First) /AP << /N 16 0 R >> >>";
    let document = Document::open(page(stated)).expect("the fixture opens");
    let mut editor = document.editor();
    let was = dictionary_of(&editor, STATED);
    let mut square = annotate::read(&editor, STATED).expect("a square");
    annotate::update(&mut editor, STATED, &square).expect("nothing is said");
    assert_eq!(dictionary_of(&editor, STATED), was, "as it was read");

    square.title = Some("Second".into());
    annotate::update(&mut editor, STATED, &square).expect("a title is said");
    let mut renamed = was.clone();
    let title = Object::String(tinker_pdf_cos::encode_text_string("Second", (1, 7)));
    renamed.insert(editor.intern(b"T"), title);
    assert_eq!(dictionary_of(&editor, STATED), renamed, "but for its title");

    // Its border, and then the rest of what was wrong.
    let border = square.border.as_mut().expect("it has a border");
    border.width = 3.0;
    square.rect.2 = 170.0;
    annotate::update(&mut editor, STATED, &square).expect("a border is said");
    let now = dictionary_of(&editor, STATED);
    let entry = |dict: &Dict, key: &[u8]| dict.get(editor.intern(key)).cloned();
    let style = now.get_dict(editor.intern(b"BS")).expect("a border");
    let dash = was.get_dict(editor.intern(b"BS")).expect("a border");
    assert_eq!(style.get_number(editor.intern(b"W")), Some(3.0));
    assert_eq!(entry(style, b"VendorDash"), entry(dash, b"VendorDash"));
    assert_eq!(entry(&now, b"Border"), None, "one entry says a border");
    for key in ["CA", "C", "M", "BM", "RC", "RD", "VendorNote"] {
        let key = key.as_bytes();
        assert_eq!(entry(&now, key), entry(&was, key), "{key:?}");
    }
    square.opacity = Some(0.5);
    square.blend_mode = Some("Multiply".into());
    annotate::update(&mut editor, STATED, &square).expect("what was wrong is said again");
    let read = annotate::read(&editor, STATED).expect("a square");
    assert_eq!(read.opacity, Some(0.5));
    assert_eq!(read.blend_mode.as_deref(), Some("Multiply"));
    assert_eq!(read.rect, (40.5, 40.0, 170.0, 120.0));
}

/// **What an annotation is made to say, it says richly too** (12.5.6.2 Table 170, `/RC`):
/// where an edit gives it other contents and leaves its rich text as it was, that is written
/// anew as them, a paragraph a line, over the default style that it has, and a text box shows
/// them. A rich text that says them already stays as it is, and so does one that the edit
/// gives it, and one of an edit that leaves the contents alone; and an annotation that has
/// none is given none.
#[test]
fn new_contents_are_said_richly_too() {
    let styled = "<body><p style=\"color:#ff0000\">A <b>A</b></p></body>";
    let anew = |paragraphs: &str| {
        let rich = format!(
            "<?xml version=\"1.0\"?><body xmlns=\"http://www.w3.org/1999/xhtml\" \
             xmlns:xfa=\"http://www.xfa.org/schema/xfa-data/1.0/\" xfa:contentType=\"text/html\" \
             xfa:APIVersion=\"tinker-pdf:1.0\" xfa:spec=\"2.4\">{paragraphs}</body>"
        );
        Some(RichText::Text(rich))
    };
    let given = |rich: &str| Some(RichText::Text(rich.to_owned()));
    type Case = (
        &'static str,
        Option<RichText>,
        fn(&mut Annotation),
        Option<RichText>,
        &'static str,
    );
    let cases: [Case; 8] = [
        (
            "other words",
            given(styled),
            |a| a.contents = Some("AA\nA".into()),
            anew("<p>AA</p><p>A</p>"),
            "AA A",
        ),
        (
            "other words than a stream has",
            Some(RichText::Stream(RICH)),
            |a| a.contents = Some("AAA".into()),
            anew("<p>AAA</p>"),
            "AAA",
        ),
        (
            "the words that it has",
            given(styled),
            |a| a.contents = Some("A\nA".into()),
            given(styled),
            "A A",
        ),
        ("no words", given(styled), |a| a.contents = None, None, ""),
        (
            "words of both kinds",
            given(styled),
            |a| {
                a.contents = Some("AAA".into());
                a.rich_text = Some(RichText::Text("<body><p>AAAA</p></body>".into()));
            },
            given("<body><p>AAAA</p></body>"),
            "AAAA",
        ),
        (
            "no rich text any more",
            given(styled),
            |a| {
                a.contents = Some("AAA".into());
                a.rich_text = None;
            },
            None,
            "AAA",
        ),
        (
            "another title",
            given(styled),
            |a| a.title = Some("Second".into()),
            given(styled),
            "A A",
        ),
        (
            "an annotation without a rich text",
            None,
            |a| a.contents = Some("AAA".into()),
            None,
            "AAA",
        ),
    ];
    for (what, rich, change, want, shown) in cases {
        let mut from = Annotation::free_text((20.0, 60.0, 180.0, 140.0), "Before", DA);
        from.rich_text = rich;
        if let AnnotationPayload::FreeText { default_style, .. } = &mut from.payload {
            *default_style = Some("font: 20pt Curvy".into());
        }
        let Edited {
            document,
            mut asked,
            read,
            ..
        } = edited(what, page("null"), &from, change);
        asked.rich_text = want;
        asked.contents = asked.contents.map(|text| text.replace('\n', "\r"));
        asked.appearances = looks_of(&read);
        assert_eq!(read, asked, "{what}");
        let last = document.page(0).expect("the page").annotations().len() - 1;
        let page = document.page(0).expect("the page");
        let text = page
            .annotation_text(last)
            .expect("it is drawn")
            .plain_text();
        let words: Vec<&str> = text.split_whitespace().collect();
        // Where nothing sets a rich text the plain one is shown.
        let plain = read.contents.clone().unwrap_or_default();
        let plain: Vec<&str> = plain.split_whitespace().collect();
        let is_set = cfg!(feature = "html");
        let shown = if is_set { shown } else { &plain.join(" ") };
        assert_eq!(words.join(" "), shown, "{what}");
        // Nothing else is said in it than an annotation made so says.
        let made = look_of(what, &read);
        let look = Look::of(&document);
        assert!(look.bitmap.data == made.bitmap.data, "{what}: made anew");
    }
}

/// **An annotation its page holds in place is changed as any other**: it is made an
/// object of its own, in the place in the list it had.
#[test]
fn an_annotation_held_in_place_is_edited() {
    let what = "an annotation held in place";
    let (first, ()) = saved(what, page("null"), |editor| {
        let mut on_the_page = dictionary_of(editor, object(3));
        let mut held = dictionary_of(editor, NOTE);
        held.insert(editor.intern(b"Rect"), rectangle([40.0, 40.0, 60.0, 60.0]));
        let list = vec![Object::Dict(held), Object::Ref(NOTE), Object::Ref(POPUP)];
        on_the_page.insert(editor.intern(b"Annots"), Object::Array(list));
        editor.put(object(3), Object::Dict(on_the_page));
    });
    let file = first.cos().bytes().to_vec();
    let (document, reference) = saved(what, file, |editor| {
        let listed = annotate::on_page(editor, 0).expect("the page").annotations;
        let mut held = listed.first().expect("it is listed").clone();
        assert_eq!(held.reference, None);
        held.contents = Some("It is.".into());
        let reference = annotate::reference_of(editor, 0, 0).expect("it is given one");
        annotate::update(editor, reference, &held).expect("it is changed");
        // The others have theirs, and what is not there has none.
        assert_eq!(annotate::reference_of(editor, 0, 1), Some(NOTE));
        assert_eq!(annotate::reference_of(editor, 0, 3), None);
        assert_eq!(annotate::reference_of(editor, 1, 0), None);
        reference
    });
    let listed = document.page(0).expect("the page").annotations();
    let said: Vec<_> = listed
        .iter()
        .map(|one| (one.reference, one.contents.as_deref()))
        .collect();
    assert_eq!(
        said,
        [
            (Some(reference), Some("It is.")),
            (Some(NOTE), Some("Is it?")),
            (Some(POPUP), None),
        ]
    );
}

/// A rectangle as a dictionary has one.
fn rectangle(corners: [f64; 4]) -> Object {
    Object::Array(corners.map(Object::Real).to_vec())
}

/// **A markup annotation is made one of another subtype**: it is drawn as that, has what
/// every markup has as it had it, and loses the entries that were the old one's.
#[test]
fn an_annotation_is_made_one_of_another_kind() {
    let mut line = Annotation::line((40.0, 60.0), (160.0, 60.0));
    line.border = Some(Border::solid(4.0));
    if let AnnotationPayload::Line {
        endings, caption, ..
    } = &mut line.payload
    {
        *endings = ("Square".into(), "Butt".into());
        *caption = true;
    }
    line.intent = Some("LineDimension".into());
    line.contents = Some("A".into());
    let line = dressed(line);
    let measured = |what: &str, change: fn(&mut Annotation)| {
        let (first, reference) = saved(what, page("null"), |editor| {
            let added = add(editor, what, &line);
            let mut dict = dictionary_of(editor, added);
            let measure = Dict::from_iter([(
                editor.intern(b"R"),
                Object::Name(tinker_pdf_cos::Name::TYPE),
            )]);
            dict.insert(editor.intern(b"Measure"), Object::Dict(measure));
            dict.insert(editor.intern(b"VendorNote"), Object::Int(7));
            editor.put_stated(added, Object::Dict(dict));
            added
        });
        let file = first.cos().bytes().to_vec();
        let (document, read) = saved(what, file, |editor| {
            let mut asked = annotate::read(editor, reference).expect("it is there");
            change(&mut asked);
            annotate::update(editor, reference, &asked)
                .unwrap_or_else(|error| panic!("{what}: {error}"));
            let read = annotate::read(editor, reference).expect("it is there");
            let mut want = asked;
            (want.rect, want.appearances) = (read.rect, looks_of(&read));
            assert_eq!(read, want, "{what}");
            read
        });
        let cos = document.cos();
        let object = cos.get(reference).expect("it is there");
        let dict = object.as_dict().expect("a dictionary");
        let mut keys: Vec<_> = dict
            .iter()
            .filter_map(|(key, _)| cos.name_bytes(*key))
            .map(|key| String::from_utf8_lossy(&key).into_owned())
            .collect();
        keys.sort();
        let look = Look::of(&document);
        let made = look_of(what, &read);
        assert!(look.bitmap.data == made.bitmap.data, "{what}: made anew");
        keys
    };
    // What each has whatever it is: DRESS's entries, /BS, /Contents, /IT and /RC.
    let common = "AF AP BM BS C CA Contents CreationDate ExData F IRT IT Lang M NM OC P Popup \
                  RC RT Rect StructParent Subj Subtype T Type VendorNote ca";
    let with = |own: &str| {
        let mut keys: Vec<_> = common.split(' ').chain(own.split(' ')).collect();
        keys.sort_unstable();
        keys.into_iter().map(str::to_owned).collect::<Vec<_>>()
    };
    let as_a_polyline = measured("a line made a polyline", |a| {
        let bent = Annotation::polyline(&[(40.0, 60.0), (100.0, 90.0), (160.0, 60.0)]);
        let endings = a.endings_mut().expect("a line has them").clone();
        (a.kind, a.payload) = (bent.kind, bent.payload);
        *a.endings_mut().expect("a polyline has them") = endings;
        a.intent = Some("PolyLineDimension".into());
    });
    assert_eq!(as_a_polyline, with("LE Measure Vertices"));
    let as_a_square = measured("a line made a square", |a| {
        let square = Annotation::square((40.0, 40.0, 160.0, 120.0));
        (a.kind, a.payload, a.rect) = (square.kind, square.payload, square.rect);
        a.intent = Some("Frame".into());
    });
    assert_eq!(as_a_square, common.split_whitespace().collect::<Vec<_>>());
}

/// **What an edit cannot say is refused**, and the document is then as it was: a change
/// to what is no annotation, what a table requires and is cleared, a value it does not
/// allow, the entries of another kind, a kind it cannot be made, and a turn that nothing
/// can hold.
#[test]
fn what_an_edit_does_not_allow_is_refused() {
    use Fault::{Missing, NotAllowed, NotFinite, OutOfRange};
    let what = "the annotations to edit";
    let corners = [(10.0, 10.0), (90.0, 10.0), (50.0, 60.0)];
    // No face has this character, so nothing is drawn.
    let unset = Annotation::free_text(ICON, "\u{10FFFD}", DA);
    let made = [
        Annotation::polygon(&corners),
        Annotation::ink(&[corners.to_vec()]),
        Annotation::highlight(&RUNS),
        Annotation::line(corners[0], corners[1]),
        Annotation::typewriter(ICON, "A", DA),
        Annotation::stamp(ICON, "Draft"),
        Annotation::redact(&RUNS),
        unset,
    ];
    let (document, added) = saved(what, page("null"), |editor| {
        made.each_ref().map(|one| add(editor, what, one))
    });
    let [polygon, ink, highlight, line, typewriter, stamp, redaction, unset] = added;
    let quarter = |rect| {
        Some(Turned {
            degrees: 90.0,
            rect,
        })
    };

    type Refused = (ObjRef, &'static str, Fault, Box<dyn Fn(&mut Annotation)>);
    let refused: Vec<Refused> = vec![
        (
            polygon,
            "Vertices",
            Missing,
            Box::new(|a| a.vertices_mut().expect("a polygon's").clear()),
        ),
        (
            polygon,
            "Vertices",
            OutOfRange,
            Box::new(|a| a.vertices_mut().expect("a polygon's").truncate(1)),
        ),
        (
            ink,
            "InkList",
            Missing,
            Box::new(|a| a.strokes_mut().expect("ink's").clear()),
        ),
        (
            ink,
            "InkList",
            OutOfRange,
            Box::new(|a| a.strokes_mut().expect("ink's").push(Vec::new())),
        ),
        (
            highlight,
            "QuadPoints",
            Missing,
            Box::new(|a| a.quads_mut().expect("a markup's").clear()),
        ),
        (
            highlight,
            "QuadPoints",
            NotFinite,
            Box::new(|a| a.quads_mut().expect("a markup's")[0][3] = f64::NAN),
        ),
        (
            line,
            "LE",
            NotAllowed,
            Box::new(|a| a.endings_mut().expect("a line's").0 = "Feather".into()),
        ),
        (
            line,
            "AP",
            NotAllowed,
            Box::new(move |a| a.turned = quarter(a.rect)),
        ),
        (
            redaction,
            "AP",
            NotAllowed,
            Box::new(move |a| a.turned = quarter(a.rect)),
        ),
        (
            unset,
            "AP",
            Missing,
            Box::new(|a| assert!(a.turn(90.0), "a text box turns")),
        ),
        (
            typewriter,
            "DA",
            Missing,
            Box::new(|a| {
                if let AnnotationPayload::FreeText {
                    default_appearance, ..
                } = &mut a.payload
                {
                    *default_appearance = None;
                }
            }),
        ),
        (
            typewriter,
            "CL",
            OutOfRange,
            Box::new(|a| a.callout_mut().expect("a text box's").push((9.0, 9.0))),
        ),
        (
            stamp,
            "Rect",
            Missing,
            Box::new(|a| a.rect = (0.0, 0.0, 0.0, 0.0)),
        ),
        (stamp, "Rect", OutOfRange, Box::new(|a| a.rect.2 = a.rect.0)),
        (
            stamp,
            "Rect",
            NotFinite,
            Box::new(|a| a.rect.1 = f64::NEG_INFINITY),
        ),
        (
            stamp,
            "Rect",
            OutOfRange,
            Box::new(move |a| a.turned = quarter((10.0, 10.0, 10.0, 90.0))),
        ),
        (
            stamp,
            "AP",
            NotFinite,
            Box::new(|a| {
                a.turned = Some(Turned {
                    degrees: f64::NAN,
                    rect: a.rect,
                });
            }),
        ),
        (
            stamp,
            "BM",
            NotAllowed,
            Box::new(|a| a.blend_mode = Some("Sideways".into())),
        ),
        (
            stamp,
            "OC",
            NotAllowed,
            Box::new(|a| a.optional_content = Some(Linked::Object(NOTE))),
        ),
    ];
    let mut editor = document.editor();
    for (index, (of, key, fault, change)) in refused.into_iter().enumerate() {
        let mut asked = annotate::read(&editor, of).expect("it is there");
        change(&mut asked);
        let answer = annotate::update(&mut editor, of, &asked);
        let refused = AnnotateError::Invalid { key, fault };
        assert_eq!(answer, Err(refused), "{index}: {asked:?}");
        assert!(!editor.is_dirty(), "{index}: nothing is written");
    }

    // A pop-up window is no markup, and a highlight's entries are no stamp's.
    let window = annotate::read(&editor, POPUP).expect("the pop-up");
    let draft = annotate::read(&editor, stamp).expect("the stamp");
    let mut as_a_window = draft.clone();
    (as_a_window.kind, as_a_window.payload) = (window.kind.clone(), window.payload);
    let mut mixed = draft.clone();
    mixed.payload = Annotation::highlight(&RUNS).payload;
    let mut cut = draft.clone();
    cut.incomplete = true;
    let key = "Subtype";
    for (of, asked, why) in [
        (
            stamp,
            &as_a_window,
            AnnotateError::Invalid {
                key,
                fault: NotAllowed,
            },
        ),
        (stamp, &mixed, AnnotateError::Payload),
        (stamp, &cut, AnnotateError::Incomplete),
        // Nothing, a stream, a page, and a dictionary with no subtype.
        (object(99), &draft, AnnotateError::NoAnnotation),
        (SOUND, &draft, AnnotateError::NoAnnotation),
        (object(3), &draft, AnnotateError::NoAnnotation),
        (GROUP, &draft, AnnotateError::NoAnnotation),
    ] {
        let answer = annotate::update(&mut editor, of, asked);
        assert_eq!(answer, Err(why), "{of:?}");
    }
    assert!(!editor.is_dirty(), "nothing is written");
}

// ---- pop-ups, replies and links ---------------------------------------------------------

/// The annotations of the page after the fixture's own two, which are `n` and `p`: each
/// by its letter among `known`, and then what it says of the others. `>` is before what it
/// replies to and `+` before what it is grouped with, its window is in brackets and what
/// one is the window of in parentheses, and one that is open has a star.
fn told(document: &Document, known: &[(char, ObjRef)]) -> String {
    let letter = |r: ObjRef| {
        let named = known.iter().find(|(_, one)| *one == r);
        named.map_or('?', |(letter, _)| *letter)
    };
    let listed = document.page(0).expect("the page").annotations();
    let told = listed.iter().map(|one| {
        let mut said = one.reference.map_or('?', letter).to_string();
        if let Some(to) = one.in_reply_to {
            let grouped = one.reply_type.as_deref() == Some("Group");
            said.extend([if grouped { '+' } else { '>' }, letter(to)]);
        }
        if let Some(window) = one.popup {
            said.extend(['[', letter(window), ']']);
        }
        if let Some(parent) = one.parent {
            said.extend(['(', letter(parent), ')']);
        }
        let open = match one.payload {
            AnnotationPayload::Text { open, .. } | AnnotationPayload::Popup { open, .. } => open,
            _ => false,
        };
        said.extend(open.then_some('*'));
        said
    });
    told.collect::<Vec<_>>().join(" ")
}

/// A document that is edited in steps, each a save of what the one before it left.
struct Steps {
    file: Vec<u8>,
    known: Vec<(char, ObjRef)>,
}

impl Steps {
    fn of(file: Vec<u8>) -> Steps {
        let known = vec![('n', NOTE), ('p', POPUP)];
        Steps { file, known }
    }

    fn at(&self, letter: char) -> ObjRef {
        let named = self.known.iter().find(|(name, _)| *name == letter);
        named.expect("it was added").1
    }

    /// Makes `edit`, after which the page is as `left` tells it.
    #[track_caller]
    fn step<T>(
        &mut self,
        what: &str,
        left: &str,
        edit: impl FnOnce(&Steps, &mut DocumentEditor) -> T,
    ) -> (Document, T) {
        let (document, edited) = saved(what, self.file.clone(), |editor| edit(self, editor));
        assert_eq!(told(&document, &self.known), left, "{what}");
        self.file = document.cos().bytes().to_vec();
        (document, edited)
    }

    /// Adds `made`, which is `letter` from here on, and is read as it was made.
    #[track_caller]
    fn add(&mut self, letter: char, left: &str, made: &Annotation) {
        let what = format!("{letter} is added");
        let (document, added) = saved(&what, self.file.clone(), |editor| add(editor, &what, made));
        self.known.push((letter, added));
        assert_eq!(told(&document, &self.known), left, "{what}");
        self.file = document.cos().bytes().to_vec();
        let read = annotate::read(&document.editor(), added).expect("it is there");
        let entries = |a: &Annotation| (a.kind.clone(), a.payload.clone(), a.border.clone());
        assert_eq!(entries(&read), entries(made), "{what}");
        assert_eq!((read.parent, read.popup), (made.parent, made.popup));
        let answers = |a: &Annotation| (a.in_reply_to, a.reply_type.clone());
        assert_eq!(answers(&read), answers(made), "{what}");
        assert_eq!(read.flags, made.flags, "{what}");
    }

    /// Changes `letter`.
    #[track_caller]
    fn change(&mut self, letter: char, left: &str, change: impl FnOnce(&Steps, &mut Annotation)) {
        let what = format!("{letter} is changed: {left}");
        let (document, mut asked) = self.step(&what, left, |steps, editor| {
            let mut asked = annotate::read(editor, steps.at(letter)).expect("it is there");
            change(steps, &mut asked);
            annotate::update(editor, steps.at(letter), &asked)
                .unwrap_or_else(|error| panic!("{what}: {error}"));
            asked
        });
        let read = annotate::read(&document.editor(), self.at(letter)).expect("it is there");
        if read.kind == AnnotationKind::Popup {
            // Whose text and colour a window shows.
            let parent = read.parent.expect("it is somebody's");
            let parent = annotate::read(&document.editor(), parent).expect("it is there");
            (asked.contents, asked.colour) = (parent.contents, parent.colour);
        }
        // By the one form, or by one it had none of.
        let looks = read.appearances.iter();
        assert_eq!(looks.count(), usize::from(read.has_appearance), "{what}");
        if !asked.appearances.is_empty() {
            assert_eq!(read.appearances, asked.appearances, "{what}");
        }
        asked.appearances = read.appearances.clone();
        assert_eq!(read, asked, "{what}");
    }

    /// Removes `letter`, and with it the others `gone` names.
    #[track_caller]
    fn remove(&mut self, letter: char, gone: &str, left: &str) -> Document {
        let what = format!("{letter} is removed");
        let (document, went) = self.step(&what, left, |steps, editor| {
            annotate::remove(editor, steps.at(letter))
                .unwrap_or_else(|error| panic!("{what}: {error}"))
        });
        let went: String = went
            .iter()
            .map(|r| self.known.iter().find(|(_, one)| one == r))
            .map(|named| named.map_or('?', |(letter, _)| *letter))
            .collect();
        assert_eq!(went, format!("{letter}{gone}"), "{what}");
        for gone in went.chars() {
            let editor = document.editor();
            assert_eq!(
                annotate::read(&editor, self.at(gone)),
                None,
                "{what}: {gone}"
            );
        }
        document
    }
}

const WINDOW: (f64, f64, f64, f64) = (110.0, 100.0, 170.0, 160.0);

/// **A pop-up, a reply and a link are made, changed and taken away** (12.5.6.2,
/// 12.5.6.5, 12.5.6.14), and after each edit the page reads as it was written: a window
/// and its annotation name each other whichever was told, a reply is said to answer what
/// it does, and a link goes to one place. An annotation that is removed takes with it what
/// answers it, what answers that and the window of each, and nothing else.
#[test]
fn popups_replies_and_links_edit() {
    // The page as it was, to the last pixel.
    let before = Document::open(page("null")).expect("the fixture opens");
    let shown = |document: &Document| {
        let page = document.page(0).expect("the page");
        page.render(&RenderOptions::default()).data
    };
    let as_it_was = shown(&before);

    let mut steps = Steps::of(page("null"));
    let mut square = Annotation::square((40.0, 40.0, 100.0, 90.0));
    square.contents = Some("Which of these?".into());
    square.colour = Some(RED.to_vec());
    steps.add('a', "n p a", &square);

    // A window, open; closed; and the note's own flag, which is another entry.
    let mut window = Annotation::popup_window(steps.at('a'), WINDOW);
    *window.open_mut().expect("a window opens") = true;
    steps.add('b', "n p a[b] b(a)*", &window);
    let open = |open: bool| {
        move |_: &Steps, one: &mut Annotation| *one.open_mut().expect("it opens") = open
    };
    steps.change('b', "n p a[b] b(a)", open(false));
    steps.change('n', "n* p a[b] b(a)", open(true));
    steps.change('n', "n p a[b] b(a)", open(false));

    // A window that was there and nobody's, given from its annotation's side, and one
    // moved from its own, once its place is free: what nobody has any more is gone.
    steps.change('n', "n[p] p(n) a[b] b(a)", |_, note| {
        note.popup = Some(POPUP);
    });
    steps.change('n', "n a[b] b(a)", |_, note| note.popup = None);
    steps.change('b', "n[b] a b(n)", |_, window| window.parent = Some(NOTE));
    steps.change('b', "n a[b] b(a)", |steps, window| {
        window.parent = Some(steps.at('a'));
    });

    // An answer, an answer to that with a window of its own, and one of a group.
    let looked = |steps: &Steps| {
        let document = Document::open(steps.file.clone()).expect("it opens");
        shown(&document)
    };
    let with_a_square = looked(&steps);
    let reply = Annotation::reply(steps.at('a'), "The second.");
    steps.add('c', "n a[b] b(a) c>a", &reply);
    let read = |steps: &Steps, letter: char| {
        let document = Document::open(steps.file.clone()).expect("it opens");
        annotate::read(&document.editor(), steps.at(letter)).expect("it is there")
    };
    let said = read(&steps, 'c');
    assert_eq!(
        said.rect,
        (40.0, 90.0, 40.0, 90.0),
        "where the square begins"
    );
    assert_eq!(said.contents.as_deref(), Some("The second."));
    assert!(!said.has_appearance && looked(&steps) == with_a_square);
    let reply = Annotation::reply(steps.at('c'), "And the third.");
    steps.add('d', "n a[b] b(a) c>a d>c", &reply);
    let window = Annotation::popup_window(steps.at('d'), WINDOW);
    steps.add('e', "n a[b] b(a) c>a d>c[e] e(d)", &window);
    let mut circle = Annotation::circle((120.0, 40.0, 160.0, 80.0));
    circle.in_reply_to = Some(steps.at('a'));
    circle.reply_type = Some("Group".into());
    steps.add('f', "n a[b] b(a) c>a d>c[e] e(d) f+a", &circle);

    // What an answer is to: another, a comment of its own, and again an answer.
    steps.change('d', "n a[b] b(a) c>a d>f[e] e(d) f+a", |steps, reply| {
        reply.in_reply_to = Some(steps.at('f'));
        reply.reply_type = Some("R".into());
    });
    steps.change('d', "n a[b] b(a) c>a d[e] e(d) f+a", |_, reply| {
        (reply.in_reply_to, reply.reply_type) = (None, None);
        reply.rect = (170.0, 10.0, 190.0, 30.0);
        reply.has_appearance = true;
    });
    steps.change('d', "n a[b] b(a) c>a d>c[e] e(d) f+a", |steps, reply| {
        reply.in_reply_to = Some(steps.at('c'));
    });
    steps.change('f', "n a[b] b(a) c>a d>c[e] e(d) f>a", |_, circle| {
        circle.reply_type = None;
    });
    steps.change('f', "n a[b] b(a) c>a d>c[e] e(d) f+a", |_, circle| {
        circle.reply_type = Some("Group".into());
    });

    // Links: made, sent elsewhere and changed.
    let whole_page = Target::Page {
        index: 0,
        view: DestKind::Fit,
    };
    let there = Target::Named(b"figures".to_vec());
    let away = Target::Uri("https://example.org/figures?of=2".into());
    let link = Annotation::link((20.0, 150.0, 80.0, 170.0));
    let what = "a link is added";
    let list = "n a[b] b(a) c>a d>c[e] e(d) f+a";
    let (document, added) = steps.step(what, &format!("{list} ?"), |_, editor| {
        assert!(editor.add_named_destination(b"figures", 0, DestKind::Fit));
        annotate::add_link(editor, 0, &link, &whole_page).expect("a link")
    });
    steps.known.push(('l', added));
    let fit = Destination::Explicit {
        page_index: Some(0),
        page_ref: Some(object(3)),
        kind: DestKind::Fit,
    };
    let goes_to = |document: &Document, target: Action| {
        let links = document.page(0).expect("the page").links();
        let [link] = &links[..] else {
            panic!("one link, and there are {links:?}");
        };
        assert_eq!(
            (link.reference, link.target.clone()),
            (Some(added), Some(target))
        );
        let editor = document.editor();
        let dict = dictionary_of(&editor, added);
        let says = [&b"A"[..], b"Dest"].map(|key| dict.contains_key(editor.intern(key)));
        assert_ne!(says[0], says[1], "one entry says it");
    };
    goes_to(&document, Action::GoTo(fit.clone()));
    let read = annotate::read(&document.editor(), added).expect("it is there");
    let mut made = link.clone();
    made.reference = Some(added);
    assert_eq!(read, made);
    let list = format!("{list} l");
    for (target, wanted) in [
        (
            &away,
            Action::Uri(b"https://example.org/figures?of=2".to_vec()),
        ),
        (
            &there,
            Action::GoTo(Destination::Named(b"figures".to_vec())),
        ),
        (&whole_page, Action::GoTo(fit)),
        (
            &Target::Uri("https://exämple.org/a b".into()),
            Action::Uri(b"https://ex%C3%A4mple.org/a%20b".to_vec()),
        ),
        (
            &away,
            Action::Uri(b"https://example.org/figures?of=2".to_vec()),
        ),
    ] {
        let what = format!("a link goes to {target:?}");
        let (document, ()) = steps.step(&what, &list, |_, editor| {
            annotate::set_link_target(editor, added, target).expect("it goes there");
        });
        goes_to(&document, wanted);
    }
    // Over two runs of text, in Table 173's order, the lower left corner first.
    steps.change('l', &list, |_, link| {
        *link.quads_mut().expect("a link has them") = vec![
            [20.0, 150.0, 80.0, 150.0, 80.0, 170.0, 20.0, 170.0],
            [20.0, 130.0, 50.0, 130.0, 50.0, 148.0, 20.0, 148.0],
        ];
        link.rect = (20.0, 130.0, 80.0, 170.0);
        link.border = Some(Border::styled(1.0, "U"));
        if let AnnotationPayload::Link { highlight, .. } = &mut link.payload {
            *highlight = "P".into();
        }
    });
    let document = Document::open(steps.file.clone()).expect("it opens");
    goes_to(
        &document,
        Action::Uri(b"https://example.org/figures?of=2".to_vec()),
    );
    steps.remove('l', "", "n a[b] b(a) c>a d>c[e] e(d) f+a");

    // A window and an answer alone, and then what began it with all that is left.
    let kept = steps.file.clone();
    steps.remove('b', "", "n a c>a d>c[e] e(d) f+a");
    steps.remove('f', "", "n a c>a d>c[e] e(d)");
    steps.remove('c', "de", "n a");
    steps.file = kept;
    let document = steps.remove('a', "bcdef", "n");
    assert_eq!(shown(&document), as_it_was);
}

/// **What an annotation cannot say of another is refused, and so is a place no link goes
/// to**: a window of nobody's, of two or of a link, an answer to itself, to what answers
/// it and to what is on no page, an answer made a comment that is nowhere; and the
/// document is then as it was.
#[test]
fn what_cannot_be_tied_is_refused() {
    use Fault::{Elsewhere, Missing, NotAllowed, OutOfRange};
    // The one stated is on no page.
    let file = page("<< /Type /Annot /Subtype /Square /Rect [10 10 90 90] >>");
    let what = "annotations that belong together";
    let square = Annotation::square((40.0, 40.0, 100.0, 90.0));
    let away = Target::Uri("https://example.org/".into());
    let (document, added) = saved(what, file, |editor| {
        let own = add(editor, what, &square);
        let window = add(editor, what, &Annotation::popup_window(own, WINDOW));
        let answer = add(editor, what, &Annotation::reply(own, "Yes"));
        let below = add(editor, what, &Annotation::reply(answer, "No"));
        let link = Annotation::link((20.0, 150.0, 80.0, 170.0));
        let link = annotate::add_link(editor, 0, &link, &away).expect("a link");
        [own, window, answer, below, link]
    });
    let [own, window, answer, below, link] = added;
    let mut editor = document.editor();
    let said = |key, fault| AnnotateError::Invalid { key, fault };

    let mut nobodys = Annotation::popup_window(own, WINDOW);
    nobodys.parent = None;
    let mut taken = square.clone();
    taken.popup = Some(window);
    let mut no_window = square.clone();
    no_window.popup = Some(answer);
    let mut below_a_reply = square.clone();
    below_a_reply.in_reply_to = Some(answer);
    below_a_reply.reply_type = Some("Group".into());
    for (made, key, fault) in [
        (nobodys, "Parent", Missing),
        (Annotation::popup_window(own, WINDOW), "Parent", NotAllowed),
        (Annotation::popup_window(link, WINDOW), "Parent", NotAllowed),
        (
            Annotation::popup_window(STATED, WINDOW),
            "Parent",
            NotAllowed,
        ),
        (taken, "Popup", NotAllowed),
        (no_window, "Popup", NotAllowed),
        (Annotation::reply(STATED, "Where?"), "IRT", NotAllowed),
        (Annotation::reply(object(99), "Who?"), "IRT", Missing),
        (below_a_reply, "IRT", NotAllowed),
    ] {
        let answer = annotate::add(&mut editor, 0, &made);
        assert_eq!(answer, Err(said(key, fault)), "{made:?}");
        assert!(!editor.is_dirty(), "/{key}: nothing is written");
    }

    type Change<'a> = &'a dyn Fn(&mut Annotation);
    let changes: [(ObjRef, &'static str, Fault, Change<'_>); 7] = [
        (answer, "IRT", NotAllowed, &|a| a.in_reply_to = Some(answer)),
        (answer, "IRT", NotAllowed, &|a| a.in_reply_to = Some(below)),
        (own, "IRT", NotAllowed, &|a| a.in_reply_to = Some(below)),
        (answer, "Rect", OutOfRange, &|a| a.in_reply_to = None),
        (answer, "Popup", NotAllowed, &|a| a.popup = Some(window)),
        (window, "Parent", Missing, &|a| a.parent = None),
        (window, "Parent", NotAllowed, &|a| a.parent = Some(link)),
    ];
    for (of, key, fault, change) in changes {
        let mut asked = annotate::read(&editor, of).expect("it is there");
        change(&mut asked);
        let answer = annotate::update(&mut editor, of, &asked);
        assert_eq!(answer, Err(said(key, fault)), "{asked:?}");
        assert!(!editor.is_dirty(), "/{key}: nothing is written");
    }

    // Where a link cannot go, what is no link, and what is no annotation.
    let to = |index: u32, view: DestKind| Target::Page { index, view };
    let nowhere = DestKind::FitH {
        top: Some(f64::NAN),
    };
    let fit = to(0, DestKind::Fit);
    let refused = [
        (link, to(1, DestKind::Fit), AnnotateError::NoPage),
        (link, to(0, nowhere), said("Dest", OutOfRange)),
        (
            link,
            Target::Named(b"figures".to_vec()),
            said("Dest", Missing),
        ),
        (
            link,
            Target::Uri("https://ex\u{fffd}mple.org/".into()),
            said("A", NotAllowed),
        ),
        (own, fit.clone(), said("Subtype", NotAllowed)),
        (object(99), fit.clone(), AnnotateError::NoAnnotation),
        (object(3), fit.clone(), AnnotateError::NoAnnotation),
    ];
    for (of, target, why) in refused {
        let answer = annotate::set_link_target(&mut editor, of, &target);
        assert_eq!(answer, Err(why.clone()), "{of:?} to {target:?}");
        if of == link {
            let made = Annotation::link((20.0, 20.0, 80.0, 30.0));
            let answer = annotate::add_link(&mut editor, 0, &made, &target);
            assert_eq!(answer, Err(why), "a new one to {target:?}");
        }
        assert!(!editor.is_dirty(), "{target:?}: nothing is written");
    }
    let no_link = annotate::add_link(&mut editor, 0, &square, &fit);
    assert_eq!(no_link, Err(said("Subtype", NotAllowed)));
    let nowhere = annotate::add(&mut editor, 0, &Annotation::link(WINDOW));
    assert_eq!(nowhere, Err(said("Dest", Missing)));
    let no_page = annotate::add_link(&mut editor, 1, &Annotation::link(WINDOW), &fit);
    assert_eq!(no_page, Err(AnnotateError::NoPage));

    // What no page has is not removed, and a widget is its field's.
    for of in [STATED, object(99), object(3), SOUND] {
        let answer = annotate::remove(&mut editor, of);
        assert_eq!(answer, Err(AnnotateError::NoAnnotation), "{of:?}");
    }
    assert!(!editor.is_dirty(), "nothing is written");
    let field = "<< /Type /Annot /Subtype /Widget /FT /Tx /T (name) /Rect [10 10 90 30] >>";
    let (document, ()) = saved("a field", page(field), |editor| {
        list_on_the_page(editor, &[STATED]);
    });
    let mut editor = document.editor();
    let answer = annotate::remove(&mut editor, STATED);
    assert_eq!(answer, Err(said("Subtype", Elsewhere)));
    assert!(!editor.is_dirty(), "nothing is written");
}

/// Several annotations of a page go at once, by where its list has them: one the page holds
/// in place goes as one that is an object does, and with each goes what is only there for
/// it.
#[test]
fn several_annotations_of_a_page_are_removed() {
    use AnnotationKind::{Circle, Popup, Square, Text, Widget};
    let field = "<< /Type /Annot /Subtype /Widget /FT /Tx /T (name) /Rect [10 70 90 90] >>";
    let (document, ()) = saved("a list of several", page(field), |editor| {
        let named =
            |editor: &DocumentEditor, name: &str| Object::Name(editor.intern(name.as_bytes()));
        let mut answer = dictionary_of(editor, NOTE);
        answer.insert(editor.intern(b"Subtype"), named(editor, "Square"));
        let mut circle = answer.clone();
        circle.insert(editor.intern(b"Subtype"), named(editor, "Circle"));
        answer.insert(editor.intern(b"IRT"), Object::Ref(NOTE));
        let list = vec![
            Object::Ref(NOTE),
            Object::Dict(answer),
            Object::Dict(circle),
            Object::Ref(STATED),
            Object::Ref(POPUP),
        ];
        let mut on_the_page = dictionary_of(editor, object(3));
        on_the_page.insert(editor.intern(b"Annots"), Object::Array(list));
        editor.put(object(3), Object::Dict(on_the_page));
    });
    let kinds = |document: &Document| -> Vec<AnnotationKind> {
        let listed = document.page(0).expect("the page").annotations();
        listed.into_iter().map(|one| one.kind).collect()
    };
    assert_eq!(kinds(&document), [Text, Square, Circle, Widget, Popup]);

    let mut editor = document.editor();
    let a_widget = AnnotateError::Invalid {
        key: "Subtype",
        fault: Fault::Elsewhere,
    };
    let on = |page: u32, which: &[usize]| BTreeMap::from([(page, which.to_vec())]);
    for (which, refused) in [
        (on(0, &[0, 3]), a_widget),
        (on(0, &[5]), AnnotateError::NoAnnotation),
        (on(0, &[2, 5]), AnnotateError::NoAnnotation),
        (on(1, &[]), AnnotateError::NoPage),
    ] {
        let answer = annotate::remove_from(&mut editor, &which);
        assert_eq!(answer, Err(refused), "{which:?}");
    }
    let none = on(0, &[]);
    assert_eq!(annotate::remove_from(&mut editor, &none), Ok(none));
    assert!(!editor.is_dirty(), "nothing is written");

    // The square answers the note, and is not asked for.
    let file = document.cos().bytes().to_vec();
    let (left, gone) = saved("two of a page's", file, |editor| {
        let listed = |from| {
            let list = annotate::on_page_from(editor, 0, from).expect("the page");
            let kinds = list.annotations.into_iter().map(|one| one.kind);
            kinds.collect::<Vec<_>>()
        };
        assert_eq!(listed(2), [Circle, Widget, Popup]);
        assert!(listed(5).is_empty());
        annotate::remove_from(editor, &on(0, &[2, 0])).expect("they are there")
    });
    assert_eq!(gone, on(0, &[0, 1, 2]));
    assert_eq!(kinds(&left), [Widget, Popup]);
}

/// Has the page list `annotations`, and no other.
fn list_on_the_page(editor: &mut DocumentEditor, annotations: &[ObjRef]) {
    let mut on_the_page = dictionary_of(editor, object(3));
    let list = annotations.iter().copied().map(Object::Ref).collect();
    on_the_page.insert(editor.intern(b"Annots"), Object::Array(list));
    editor.put(object(3), Object::Dict(on_the_page));
}

/// **What answered an annotation that is gone is a comment of its own**: its `/IRT`
/// refers to nothing, which is as if it had none (7.3.10).
#[test]
fn an_answer_to_nothing_is_a_comment() {
    let stated = "<< /Type /Annot /Subtype /Text /Rect [10 10 30 30] /Contents (Still here) \
                  /IRT 99 0 R /RT /R /Popup 98 0 R >>";
    let document = Document::open(page(stated)).expect("the fixture opens");
    let read = annotate::read(&document.editor(), STATED).expect("a note");
    assert_eq!((read.in_reply_to, read.popup), (None, None));
    assert_eq!(read.contents.as_deref(), Some("Still here"));

    // And is changed as one, and answered.
    let (document, answer) = saved("an answer to nothing", page(stated), |editor| {
        list_on_the_page(editor, &[NOTE, POPUP, STATED]);
        let mut asked = annotate::read(editor, STATED).expect("a note");
        asked.contents = Some("And here".into());
        annotate::update(editor, STATED, &asked).expect("it is changed");
        annotate::add(editor, 0, &Annotation::reply(STATED, "So it is")).expect("answered")
    });
    let known = [('n', NOTE), ('p', POPUP), ('s', STATED), ('a', answer)];
    assert_eq!(told(&document, &known), "n p s a>s");
}

/// **A link that is removed leaves the structure tree** (14.7.4.3): the element that has
/// its text keeps that, and one that had nothing else goes, with no reference left to
/// either; and the page reads as it did.
#[test]
fn a_tagged_link_leaves_its_text() {
    let mut builder = DocumentBuilder::new();
    builder.add_base_font(b"F1", b"Helvetica");
    let away = Target::Uri("https://example.org/".into());
    builder.add_page(200.0, 200.0, |page| {
        page.tagged(b"P", |page| {
            page.text(b"F1", 12.0, 20.0, 150.0, "See ");
            page.tagged(b"Link", |page| {
                page.text(b"F1", 12.0, 50.0, 150.0, "the figures");
                assert!(page.link(50.0, 145.0, 110.0, 165.0, &away));
            });
        });
        // Over a picture, and with no text.
        page.tagged(b"Link", |page| {
            assert!(page.link(20.0, 20.0, 60.0, 60.0, &away));
        });
    });
    let built = written_support::authored("a tagged page with two links", builder.finish());
    let outline = |document: &Document| {
        let tree = document.structure().expect("it is tagged");
        assert!(tree.warnings.is_empty(), "{:?}", tree.warnings);
        let types = tree.elements();
        let types: Vec<_> = types.iter().map(|one| one.standard_type.clone()).collect();
        let text = document.page(0).expect("the page").text();
        let read = tree.text_for_page(0, &text);
        assert_eq!((read.orphans, read.unmarked), (0, 0));
        (types.join(" "), tree.object_count(), read.plain_text())
    };
    let before = outline(&built);
    assert_eq!((before.0.as_str(), before.1), ("Document P Link Link", 2));

    let links = built.page(0).expect("the page").annotations();
    let mut file = built.cos().bytes().to_vec();
    for (link, types, objects) in [
        (&links[0], "Document P Link Link", 1),
        (&links[1], "Document P Link", 0),
    ] {
        let link = link.reference.expect("it is an object");
        let (document, gone) = saved("a tagged link is removed", file, |editor| {
            annotate::remove(editor, link).expect("it is there")
        });
        assert_eq!(gone, [link]);
        let after = outline(&document);
        assert_eq!((after.0.as_str(), after.1), (types, objects));
        assert_eq!(after.2, before.2, "the page reads as it did");
        file = document.cos().bytes().to_vec();
    }
}

/// Writes `entries` into the dictionary that is `of`, as whoever knows of no appearance
/// does.
fn write_into(editor: &mut DocumentEditor, of: ObjRef, entries: &[(&str, Object)]) {
    let mut dict = dictionary_of(editor, of);
    for (key, value) in entries {
        dict.insert(editor.intern(key.as_bytes()), value.clone());
    }
    editor.put(of, Object::Dict(dict));
}

/// **An appearance follows its annotation whoever changes that, and no other's does**
/// (12.5.5): of the squares on a page, those that are to look otherwise are drawn again,
/// once, by the forms they are drawn by; those of the rest are as they were; and the file
/// that was opened has none of it until it is saved.
#[test]
fn the_update_cycle_regenerates_exactly_the_changed() {
    let what = "squares somebody else changes";
    let red = || Object::Array(RED.map(Object::Real).to_vec());
    let blue = || Object::Array(BLUE.map(Object::Real).to_vec());
    // Sixty units a side, and the border of the first is an object of its own.
    let (first, squares) = saved(what, page("<< /W 4 /S /S >>"), |editor| {
        let squares = [(20.0, 120.0), (120.0, 120.0), (20.0, 20.0), (120.0, 20.0)];
        let squares = squares.map(|(x, y)| {
            let mut square = Annotation::square((x, y, x + 60.0, y + 60.0));
            square.colour = Some(RED.to_vec());
            square.border = Some(Border::solid(4.0));
            add(editor, what, &square)
        });
        write_into(editor, squares[0], &[("BS", Object::Ref(STATED))]);
        assert_eq!(annotate::refresh(editor, 0), Ok(Vec::new()), "as it was");
        squares
    });
    let [a, b, c, d] = squares;
    let look = |editor: &DocumentEditor, of: ObjRef| {
        let read = annotate::read(editor, of).expect("a square");
        assert_eq!(read.appearances.len(), 1);
        let form = read.appearances[0].form;
        (form, editor.stream_decoded(form).expect("its content"))
    };

    let file = first.cos().bytes().to_vec();
    let mut editor = first.editor();
    type Change<'a> = &'a dyn Fn(&mut DocumentEditor);
    let rounds: [(&str, Change<'_>, &[ObjRef]); 6] = [
        ("nothing", &|_| {}, &[]),
        (
            "the colour of one and the border another refers to",
            &|editor| {
                write_into(editor, b, &[("C", blue())]);
                write_into(editor, STATED, &[("W", Object::Int(8))]);
            },
            &[a, b],
        ),
        (
            "where one is, whose another is, and what a note says",
            &|editor| {
                write_into(editor, c, &[("Rect", rectangle([25.0, 25.0, 85.0, 85.0]))]);
                let text = Object::String(tinker_pdf_cos::encode_text_string("Mine", (1, 7)));
                write_into(editor, d, &[("T", text.clone())]);
                write_into(editor, NOTE, &[("Contents", text)]);
            },
            &[],
        ),
        (
            "how opaque every one is",
            &|editor| {
                for square in squares {
                    write_into(editor, square, &[("CA", Object::Real(0.5))]);
                }
            },
            &[a, b, c, d],
        ),
        (
            "a colour there and back",
            &|editor| {
                write_into(editor, d, &[("C", blue())]);
                write_into(editor, d, &[("C", red())]);
            },
            &[],
        ),
        (
            "one of them",
            &|editor| write_into(editor, d, &[("C", blue())]),
            &[d],
        ),
    ];
    for (what, change, again) in rounds {
        let before = squares.map(|square| look(&editor, square));
        change(&mut editor);
        let drawn = annotate::refresh(&mut editor, 0).expect("the page");
        assert_eq!(drawn, again, "{what}");
        for (square, before) in squares.into_iter().zip(before) {
            let after = look(&editor, square);
            let is_other = after.1 != before.1;
            assert_eq!(is_other, again.contains(&square), "{what}: {square:?}");
            assert!(is_other || after == before, "{what}: {square:?}");
        }
        let written = editor.changed_numbers();
        assert_eq!(annotate::refresh(&mut editor, 0), Ok(Vec::new()), "{what}");
        assert_eq!(editor.changed_numbers(), written, "{what}");
    }
    // Two of them were drawn twice, and one is what they are drawn by.
    let forms = editor.changed_numbers().into_iter();
    let forms = forms.filter(|num| editor.is_stream(object(*num)));
    assert_eq!(forms.count(), squares.len());

    let holds = |document: &Document, look: &[u8]| {
        let cos = document.cos();
        (1..=cos.max_object_number()).any(|num| {
            cos.stream_decoded(object(num))
                .is_ok_and(|data| data == look)
        })
    };
    let looks = squares.map(|square| look(&editor, square).1);
    assert_eq!(first.cos().bytes(), file, "the file is as it was");
    assert!(looks.iter().all(|look| !holds(&first, look)));
    let after = editor.save(&WriteOptions {
        mode: WriteMode::Incremental,
        ..WriteOptions::default()
    });
    let after = written_support::rewritten(what, file, after);
    assert!(looks.iter().all(|look| holds(&after, look)));

    // Six units in, only the first has a border now; and each is half there.
    let half = |colour: [f64; 3]| [0, 1, 2].map(|part| (GROUND[part] + colour[part]) / 2.0);
    let shown = [
        ((22.0, 150.0), RED, half(RED)),
        ((26.0, 150.0), GROUND, half(RED)),
        ((122.0, 150.0), RED, half(BLUE)),
        ((126.0, 150.0), GROUND, GROUND),
        ((22.0, 50.0), RED, GROUND),
        ((27.0, 50.0), GROUND, half(RED)),
        ((122.0, 50.0), RED, half(BLUE)),
    ];
    let [first, after] = [&first, &after].map(Look::of);
    for ((x, y), before, now) in shown {
        for (look, want) in [(&first, before), (&after, now)] {
            let got = look.at(x, y);
            assert!(
                near(got, bytes(want), 1),
                "({x}, {y}) is {got:?}, not {want:?}"
            );
        }
    }
}

/// A page to take a picture of, sixty units wide and thirty high before `/Rotate` turns
/// it. A third of it is red with text on it, a third is green in a layer that is on, 7,
/// and a third is blue in one that is off, 8. Of its annotations one is half yellow and
/// multiplies, one is in each layer, one is hidden, and two have an appearance that is in
/// one of the layers.
fn pictured(rotate: u32) -> Vec<u8> {
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [7 0 R 8 0 R] \
          /D << /OFF [8 0 R] /Order [7 0 R 8 0 R] >> >> >>"
            .to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 90 90] /CropBox [5 5 65 35] \
             /Rotate {rotate} /Contents 9 0 R \
             /Annots [10 0 R 11 0 R 12 0 R 13 0 R 15 0 R 16 0 R] \
             /Resources << /Font << /Cv 4 0 R >> /Properties << /On 7 0 R /Off 8 0 R >> >> >>"
        )
        .into_bytes(),
    ];
    objects.extend(curvy_objects());
    let shown_by = |form: u32, rect: &str, entries: &str| {
        format!(
            "<< /Type /Annot /Subtype /Square /Rect [{rect}] {entries} \
             /AP << /N {form} 0 R >> >>"
        )
        .into_bytes()
    };
    let annotation = |rect: &str, entries: &str| shown_by(14, rect, entries);
    let form = |entries: &str| {
        stream_object(
            &format!("/Type /XObject /Subtype /Form /BBox [0 0 2 1] {entries}"),
            b"1 1 0 rg 0 0 1 1 re f",
        )
    };
    objects.extend([
        b"<< /Type /OCG /Name (On) >>".to_vec(),
        b"<< /Type /OCG /Name (Off) >>".to_vec(),
        stream_object(
            "",
            b"1 0 0 rg 5 5 20 30 re f 0 g BT /Cv 12 Tf 8 9 Td (A) Tj ET \
              /OC /On BDC 0 1 0 rg 25 5 20 30 re f EMC /OC /Off BDC 0 0 1 rg 45 5 20 30 re f EMC",
        ),
        annotation("10 20 20 30", "/BM /Multiply"),
        annotation("30 20 40 30", "/OC 7 0 R"),
        annotation("50 20 60 30", "/OC 8 0 R"),
        annotation("10 8 60 12", "/F 2"),
        form(""),
        shown_by(17, "30 8 40 14", ""),
        shown_by(18, "50 8 60 14", ""),
        form("/OC 7 0 R"),
        form("/OC 8 0 R"),
    ]);
    pdf_file(&objects)
}

/// How many pixels a unit is in what [`assert_shows`] is of.
const SCALE: f64 = 4.0;

/// `list` as it is shown for whom it was recorded.
fn shown_by(list: &DisplayList) -> Bitmap {
    list.render(&RenderOptions {
        usage: list.usage(),
        layers: list.layers().clone(),
        ..RenderOptions::at_dpi(72.0 * SCALE)
    })
}

/// That `page`, whose paper is white, has `picture` on it with its lower left corner at
/// a point, and nothing else.
#[track_caller]
fn assert_shows(what: &str, page: &Bitmap, picture: &Bitmap, (left, bottom): Point) {
    let pixel = |bitmap: &Bitmap, column: usize, row: usize| {
        let at = row * bitmap.stride + column * bitmap.components();
        [bitmap.data[at], bitmap.data[at + 1], bitmap.data[at + 2]]
    };
    let left = (left * SCALE) as usize;
    let top = page.height as usize - (bottom * SCALE) as usize - picture.height as usize;
    for row in 0..page.height as usize {
        for column in 0..page.width as usize {
            let there = (column.wrapping_sub(left), row.wrapping_sub(top));
            let is_there = there.0 < picture.width as usize && there.1 < picture.height as usize;
            let want = if is_there {
                pixel(picture, there.0, there.1)
            } else {
                [255; 3]
            };
            let got = pixel(page, column, row);
            assert!(
                near(got, want, 2),
                "{what}: ({column}, {row}) is {got:?}, not {want:?}"
            );
        }
    }
}

/// **An annotation is shown by what a display list draws** (12.5.5): the page as it is
/// seen, whichever way it is turned, under the usage and the layers the list was recorded
/// for, and with the annotations it has there. In the file it is text and paths, and what
/// the list left out is in a layer that is off for everybody.
#[test]
fn an_annotation_is_shown_by_what_a_list_draws() {
    let flipped = LayerOptions {
        overrides: vec![(object(7), false), (object(8), true)],
        ..LayerOptions::default()
    };
    for (rotate, (width, height)) in [
        (0, (60.0, 30.0)),
        (90, (30.0, 60.0)),
        (180, (60.0, 30.0)),
        (270, (30.0, 60.0)),
    ] {
        let source = Document::open(pictured(rotate)).expect("the fixture opens");
        let source = source.page(0).expect("a page");
        let lists = [
            source.display_list(),
            source.display_list_with(Some(Usage::View), &flipped),
        ];
        let mut pictures = Vec::new();
        for list in &lists {
            let what = format!("a page turned by {rotate}, {:?}", list.layers().overrides);
            let file = page_file((SIDE, SIDE), "", &[]);
            let (document, stamp) = saved(&what, file, |editor| {
                let made = Annotation::stamp((40.0, 50.0, 40.0 + width, 50.0 + height), "Seal");
                let stamp = add(editor, &what, &made);
                annotate::set_appearance(editor, stamp, AppearanceKind::Normal, None, list)
                    .unwrap_or_else(|error| panic!("{what}: {error}"));
                assert_eq!(annotate::refresh(editor, 0), Ok(Vec::new()), "{what}");
                stamp
            });
            let page = document.page(0).expect("the page");
            let picture = shown_by(list);
            for usage in [None, Some(Usage::View)] {
                let options = RenderOptions {
                    usage,
                    ..RenderOptions::at_dpi(72.0 * SCALE)
                };
                assert_shows(&what, &page.render(&options), &picture, (40.0, 50.0));
            }
            pictures.push(picture.data);

            // It is text where the page's is, and nobody turns the rest on.
            let text = page.annotation_text(0).expect("it draws");
            assert_eq!(text.plain_text().trim(), "A", "{what}");
            let groups = document.layers();
            let groups: Vec<_> = groups.iter().map(|one| (&*one.name, one.visible)).collect();
            assert_eq!(groups, [("Hidden", false)], "{what}");
            let hidden = document.layers()[0].reference;
            let turned_on = LayerOptions {
                overrides: vec![(hidden, true)],
                ..LayerOptions::default()
            };
            let options = RenderOptions {
                layers: turned_on,
                ..RenderOptions::at_dpi(72.0 * SCALE)
            };
            let drawn = page.render(&options);
            assert_shows(&what, &drawn, &shown_by(list), (40.0, 50.0));
            assert!(annotate::read(&document.editor(), stamp).is_some());
        }
        assert_ne!(pictures[0], pictures[1], "the layers are others");
    }
}

/// A page of one colour, sixty units wide and thirty high.
fn plain(colour: [f64; 3]) -> DisplayList {
    let [r, g, b] = colour;
    let content = format!("{r} {g} {b} rg 0 0 60 30 re f");
    let file = pdf_file(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 60 30] /Contents 4 0 R >>".to_vec(),
        stream_object("", content.as_bytes()),
    ]);
    let document = Document::open(file).expect("the fixture opens");
    document.page(0).expect("a page").display_list()
}

/// **An annotation has one picture for the pointer over it and one for a button held
/// down, and one for each of its states** (12.5.5, Table 168), given and taken away one
/// by one; what it has none of is drawn as it is normally.
#[test]
fn an_annotation_is_shown_by_what_is_done_with_it() {
    use AppearanceKind::{Down, Normal, Rollover};
    // A state whose name is spelled in no Unicode, and a button in no state.
    let stated = "<< /Type /Annot /Subtype /Widget /Rect [20 20 80 50] /P 3 0 R /F 4 \
         /FT /Btn /Ff 49152 /T (choice) /AP << /N << /Oui#E9 16 0 R >> >> >>";
    let white = [1.0; 3];
    let button = |what: &str, file: Vec<u8>, edit: &dyn Fn(&mut DocumentEditor)| {
        let (document, ()) = saved(what, file, |editor| {
            list_on_the_page(editor, &[NOTE, STATED]);
            edit(editor);
        });
        let read = annotate::read(&document.editor(), STATED).expect("it is there");
        let listed: Vec<_> = read
            .appearances
            .iter()
            .map(|one| (one.kind, one.state.clone().unwrap_or_default()))
            .collect();
        let page = document.page(0).expect("the page");
        let shown = AppearanceKind::ALL.map(|kind| {
            let options = RenderOptions::default();
            let drawn = page.render_annotation_appearance(1, kind, &options);
            let drawn = drawn.unwrap_or_else(|why| panic!("{what}: {kind:?}: {why}"));
            [drawn.data[0], drawn.data[1], drawn.data[2]]
        });
        let normally = page.render_annotation(1, &RenderOptions::default());
        assert_eq!(normally.expect("it is drawn").data[..3], shown[0]);
        let file = document.cos().bytes().to_vec();
        (file, listed, read.appearance_state, shown)
    };
    let of = |kind, state: &str| (kind, state.to_owned());
    let set = |editor: &mut DocumentEditor, kind, state: Option<&str>, colour| {
        annotate::set_appearance(editor, STATED, kind, state, &plain(colour)).expect("it is set");
    };

    let odd = "Oui\u{FFFD}";
    let (file, listed, state, shown) = button("three of a state", page(stated), &|editor| {
        set(editor, Normal, Some(odd), RED);
        set(editor, Normal, Some("Off"), white);
        set(editor, Down, Some(odd), BLUE);
        set(editor, Rollover, None, GROUND);
    });
    assert_eq!(
        listed,
        [
            of(Normal, odd),
            of(Normal, "Off"),
            of(Rollover, ""),
            of(Down, odd)
        ],
        "the state there was is that one"
    );
    assert_eq!(state.as_deref(), Some(odd), "the first it was given");
    assert_eq!(shown, [RED, GROUND, BLUE].map(bytes));

    // In the other state, which has none for a button held down.
    let (file, _, _, shown) = button("the other state", file, &|editor| {
        let off = Object::Name(editor.intern(b"Off"));
        write_into(editor, STATED, &[("AS", off)]);
    });
    assert_eq!(shown, [white, GROUND, white].map(bytes));

    let (file, listed, state, shown) = button("less of them", file, &|editor| {
        for (kind, state) in [(Rollover, None), (Down, Some(odd)), (Normal, Some(odd))] {
            annotate::remove_appearance(editor, STATED, kind, state).expect("it is there");
        }
    });
    assert_eq!(listed, [of(Normal, "Off")]);
    assert_eq!(state.as_deref(), Some("Off"));
    assert_eq!(shown, [white; 3].map(bytes));

    // One for every state in the place of that, and then there is no state.
    let (_, listed, state, shown) = button("one whatever its state", file, &|editor| {
        set(editor, Normal, None, BLUE);
        set(editor, Rollover, Some("Off"), GROUND);
        set(editor, Rollover, None, RED);
    });
    assert_eq!(listed, [of(Normal, ""), of(Rollover, "")]);
    assert_eq!(state, None);
    assert_eq!(shown, [BLUE, RED, BLUE].map(bytes));
}

/// **A picture stands for as long as it can be one of its annotation**: it is moved and
/// turned with that; a square's is not one of a square of another colour, which is drawn
/// again whoever changed it; and a stamp's is one until it is another stamp.
#[test]
fn a_picture_stands_while_it_is_one_of_its_annotation() {
    let what = "pictures of a square and of a stamp";
    let (width, height) = (60.0, 30.0);
    let square = Annotation::square((20.0, 20.0, 20.0 + width, 20.0 + height));
    let stamp = Annotation::stamp((100.0, 100.0, 100.0 + width, 100.0 + height), "Seal");
    let (document, [square, stamp]) = saved(what, page_file((SIDE, SIDE), "", &[]), |editor| {
        let added = [square, stamp].map(|one| add(editor, what, &one));
        for of in added {
            for (kind, colour) in AppearanceKind::ALL.into_iter().zip([RED, BLUE, GROUND]) {
                annotate::set_appearance(editor, of, kind, None, &plain(colour)).expect("set");
            }
        }
        added
    });
    let forms = |editor: &DocumentEditor, of: ObjRef| {
        let read = annotate::read(editor, of).expect("it is there");
        let forms = read.appearances.iter().map(|one| one.form);
        forms.collect::<Vec<_>>()
    };
    let mut editor = document.editor();
    let given = [square, stamp].map(|of| forms(&editor, of));
    assert_eq!(given.each_ref().map(Vec::len), [3, 3]);

    let change = |editor: &mut DocumentEditor, of, change: &dyn Fn(&mut Annotation)| {
        let mut asked = annotate::read(editor, of).expect("it is there");
        change(&mut asked);
        annotate::update(editor, of, &asked).expect("it is changed");
    };
    for of in [square, stamp] {
        change(&mut editor, of, &|one| {
            one.title = Some("Reviewer".into());
            one.move_by(5.0, 5.0);
        });
    }
    assert_eq!([square, stamp].map(|of| forms(&editor, of)), given);
    for of in [square, stamp] {
        change(&mut editor, of, &|one| assert!(one.turn(90.0)));
        assert_eq!(forms(&editor, of).len(), 3, "turned, in frames");
    }
    // Upright again, the stamp of another colour, and the square moved by hand.
    for of in [square, stamp] {
        change(&mut editor, of, &|one| assert!(one.turn(-90.0)));
    }
    assert_eq!([square, stamp].map(|of| forms(&editor, of)), given);
    let place = rectangle([20.0, 20.0, 20.0 + width, 20.0 + height]);
    write_into(&mut editor, square, &[("Rect", place)]);
    let blue = Object::Array(BLUE.map(Object::Real).to_vec());
    write_into(&mut editor, stamp, &[("C", blue.clone())]);
    assert_eq!(annotate::refresh(&mut editor, 0), Ok(Vec::new()));
    assert_eq!([square, stamp].map(|of| forms(&editor, of)), given);

    // A blue square, drawn as one, and another stamp.
    write_into(&mut editor, square, &[("C", blue)]);
    let name = Object::Name(editor.intern(b"Paid"));
    write_into(&mut editor, stamp, &[("Name", name)]);
    assert_eq!(annotate::refresh(&mut editor, 0), Ok(vec![square, stamp]));
    for (of, given) in [square, stamp].into_iter().zip(&given) {
        let now = forms(&editor, of);
        assert_eq!(now.len(), 1, "with nothing else for the pointer");
        assert!(!given.contains(&now[0]));
    }

    // And one is drawn over a picture that would stand when that is asked for.
    annotate::set_appearance(
        &mut editor,
        stamp,
        AppearanceKind::Normal,
        None,
        &plain(RED),
    )
    .expect("set");
    let content = |editor: &DocumentEditor| {
        let form = forms(editor, stamp)[0];
        editor.stream_decoded(form).expect("its content")
    };
    let given = content(&editor);
    annotate::redraw(&mut editor, stamp).expect("a stamp is drawn");
    assert_ne!(content(&editor), given);
}

/// **What an annotation cannot be shown by is refused by its entry, and nothing of it is
/// written**: a window has no appearance (12.5.6.14), none is seen without a rectangle, a
/// state is a name, and a normal appearance is one an annotation cannot be without.
#[test]
fn what_an_annotation_cannot_be_shown_by_is_refused() {
    use AppearanceKind::{Down, Normal, Rollover};
    use Fault::{Missing, NotAllowed, OutOfRange};
    let said = |key, fault| Err(AnnotateError::Invalid { key, fault });
    let square = "/Subtype /Square /Rect [40 40 100 90] /C [1 0 0]";
    let picture = plain(RED);
    let refused =
        |stated: &str,
         want: Result<(), AnnotateError>,
         ask: &dyn Fn(&mut DocumentEditor) -> Result<(), AnnotateError>| {
            let file = page(&format!("<< /Type /Annot {stated} >>"));
            let document = Document::open(file).expect("the fixture opens");
            let mut editor = document.editor();
            assert_eq!(ask(&mut editor), want, "{stated}");
            assert!(!editor.is_dirty(), "{stated}: something was written");
        };
    for (stated, of, kind, state, want) in [
        (
            square,
            object(99),
            Normal,
            None,
            Err(AnnotateError::NoAnnotation),
        ),
        (
            square,
            GROUP,
            Normal,
            None,
            Err(AnnotateError::NoAnnotation),
        ),
        (square, POPUP, Normal, None, said("AP", NotAllowed)),
        (square, STATED, Normal, Some(""), said("AP", NotAllowed)),
        (square, STATED, Down, Some("O\0n"), said("AP", NotAllowed)),
        (
            "/Subtype /Square /Rect [40 40 100 40]",
            STATED,
            Normal,
            None,
            said("Rect", OutOfRange),
        ),
        (
            "/Subtype /Square",
            STATED,
            Normal,
            None,
            said("Rect", OutOfRange),
        ),
        // A widget and a link are drawn by nobody but whoever gives them a picture.
        (
            "/Subtype /Widget /Rect [0 0 9 9]",
            STATED,
            Rollover,
            None,
            said("AP", Missing),
        ),
        (
            "/Subtype /Link /Rect [0 0 9 9]",
            STATED,
            Down,
            Some("On"),
            said("AP", Missing),
        ),
    ] {
        refused(stated, want, &|editor| {
            annotate::set_appearance(editor, of, kind, state, &picture)
        });
    }
    let shown = format!("{square} /AP << /N << /On 16 0 R /Off 16 0 R >> /R 16 0 R >>");
    let once = format!("{square} /AP << /N << /On 16 0 R >> /R 16 0 R >>");
    for (stated, of, kind, state, want) in [
        (
            &shown,
            object(99),
            Normal,
            None,
            Err(AnnotateError::NoAnnotation),
        ),
        (&shown, STATED, Down, None, said("AP", Missing)),
        (&shown, STATED, Rollover, Some("On"), said("AP", Missing)),
        (&shown, STATED, Normal, Some("Else"), said("AP", Missing)),
        (&shown, STATED, Normal, Some(""), said("AP", NotAllowed)),
        (&shown, STATED, Normal, None, said("AP", Missing)),
        (&once, STATED, Normal, Some("On"), said("AP", Missing)),
    ] {
        refused(stated, want, &|editor| {
            annotate::remove_appearance(editor, of, kind, state)
        });
    }
    for (stated, of, want) in [
        (square, object(99), Err(AnnotateError::NoAnnotation)),
        (
            "/Subtype /Widget /Rect [0 0 9 9]",
            STATED,
            said("AP", Missing),
        ),
        (
            "/Subtype /Link /Rect [0 0 9 9]",
            STATED,
            said("AP", Missing),
        ),
        (
            "/Subtype /Square /Rect [0 0 9 9] /C (red)",
            STATED,
            said("AP", Missing),
        ),
        (square, POPUP, said("AP", Missing)),
    ] {
        refused(stated, want, &|editor| annotate::redraw(editor, of));
    }
    refused(square, Err(AnnotateError::NoPage), &|editor| {
        annotate::refresh(editor, 1).map(|_| ())
    });
}

/// How far `inner` is inside `outer`, at its left, top, right and bottom.
fn around(outer: (f64, f64, f64, f64), inner: (f64, f64, f64, f64)) -> [f64; 4] {
    let hundredths = |side: f64| (side * 100.0).round() / 100.0;
    [
        hundredths(inner.0 - outer.0),
        hundredths(outer.3 - inner.3),
        hundredths(outer.2 - inner.2),
        hundredths(inner.1 - outer.1),
    ]
}

/// That `written` has the entries `stated` has, those `worked_out` for it aside.
#[track_caller]
fn assert_states(
    what: &str,
    cos: &CosDocument,
    stated: &Dict,
    written: &Dict,
    worked_out: &[&str],
) {
    let spelled =
        |name| String::from_utf8_lossy(&cos.name_bytes(name).expect("a name")).into_owned();
    for (key, value) in stated.iter() {
        let got = written.get(*key).unwrap_or(&Object::Null);
        assert!(
            is_stated(cos, value, got),
            "{what}: /{} is {got:?}, and {value:?} is stated",
            spelled(*key)
        );
    }
    for (key, _) in written.iter() {
        let key_name = spelled(*key);
        assert!(
            stated.contains_key(*key) || worked_out.contains(&key_name.as_str()),
            "{what}: /{key_name} is not stated"
        );
    }
}

/// Whether `written` says what `stated` does: a number by its value, and an object of
/// its own where the other has it in place.
fn is_stated(cos: &CosDocument, stated: &Object, written: &Object) -> bool {
    match (stated, written) {
        (Object::Ref(stated), Object::Ref(written)) => stated == written,
        (_, Object::Ref(_)) => is_stated(cos, stated, &cos.resolve(written)),
        (Object::Array(stated), Object::Array(written)) => {
            let mut pairs = stated.iter().zip(written);
            stated.len() == written.len() && pairs.all(|(s, w)| is_stated(cos, s, w))
        }
        (Object::Dict(stated), Object::Dict(written)) => {
            let has = |(key, value): &(_, Object)| {
                written
                    .get(*key)
                    .is_some_and(|got| is_stated(cos, value, got))
            };
            stated.iter().count() == written.iter().count() && stated.iter().all(has)
        }
        (Object::String(stated), Object::String(written)) => stated.bytes == written.bytes,
        _ => match (stated.as_number(), written.as_number()) {
            (None, None) => stated == written,
            (stated, written) => stated == written,
        },
    }
}
