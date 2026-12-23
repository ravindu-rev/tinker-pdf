//! Viewports and rectilinear measures (ISO 32000-1 12.9), read and written, and what is
//! measured by them.

use tinker_pdf::annotate::{self, AnnotateError};
use tinker_pdf::measure::{
    add_viewport, caption_dimension, caption_dimensions, remove_viewport, set_measured,
    set_viewport, Axes, CaptionError, Fault, FractionStyle, Measure, MeasureError, Measured,
    Measurement, NumberFormat, RectilinearMeasure, Scale, UnitPlace, Unmeasured, Viewport,
    MAX_MEASURE_BYTES,
};
use tinker_pdf::{
    Annotation, AnnotationPayload, Dict, Document, DocumentBuilder, DocumentEditor, FormXObject,
    ObjRef, Object, Page, PathSegment, RenderOptions, RichText, WriteMode, WriteOptions,
};

mod written_support;
use written_support::authored;

const MODES: [WriteMode; 2] = [WriteMode::Incremental, WriteMode::Rewrite];

/// Two empty pages.
fn plain() -> Document {
    let mut builder = DocumentBuilder::new();
    for _ in 0..2 {
        builder.add_page(200.0, 100.0, |_| {});
    }
    authored("two empty pages", builder.finish())
}

/// What `editor` saves in `mode`, held to the validate-on-save helper.
#[track_caller]
fn saved(editor: &DocumentEditor, mode: WriteMode) -> Document {
    let bytes = editor.save(&WriteOptions {
        mode,
        ..WriteOptions::default()
    });
    authored(&format!("saved, {mode:?}"), &bytes)
}

/// The dictionary `path` leads to from the first page's, each step a key of a
/// dictionary or, as `[n]`, a place in an array.
#[track_caller]
fn at(doc: &Document, path: &[&str]) -> Dict {
    let cos = doc.cos();
    let mut object = cos
        .get(doc.editor().page_ref(0).expect("a page"))
        .expect("read");
    for step in path {
        let next = match step.strip_prefix('[') {
            Some(place) => {
                let place: usize = place.trim_end_matches(']').parse().expect("a place");
                object.as_array().expect("an array")[place].clone()
            }
            None => object
                .as_dict()
                .expect("a dictionary")
                .get(cos.intern(step.as_bytes()))
                .unwrap_or_else(|| panic!("no /{step}"))
                .clone(),
        };
        object = cos.resolve(&next);
    }
    object.as_dict().expect("a dictionary").clone()
}

/// The keys of `dict`, in its order.
fn keys(doc: &Document, dict: &Dict) -> Vec<String> {
    dict.iter()
        .map(|(key, _)| {
            let bytes = doc.cos().name_bytes(*key).expect("a name");
            String::from_utf8_lossy(&bytes).into_owned()
        })
        .collect()
}

/// A measure that states every entry of Table 262, its formats every entry of
/// Table 263 between them.
fn every_entry() -> RectilinearMeasure {
    let mut metres = NumberFormat::new("m", 0.035_277_777_777_777_8);
    metres.thousands = Some(String::new());
    metres.decimal_mark = Some(",".to_owned());
    metres.before_unit = Some("\u{2009}".to_owned());
    metres.after_unit = Some(String::new());
    metres.unit_place = Some(UnitPlace::After);
    metres.exact = Some(true);
    let metres = metres.with_fraction(FractionStyle::Decimal, 1000);

    let mut acres = NumberFormat::new("acres", 640.0);
    acres.unit_place = Some(UnitPlace::Before);
    acres.exact = Some(false);

    let mut measure = RectilinearMeasure::new(
        "in X 1 cm = 1 m, in Y 1 cm = 30 m",
        vec![metres],
        vec![
            NumberFormat::new("mi", 1.0),
            NumberFormat::new("ft", 5280.0),
            NumberFormat::new("in", 12.0).with_fraction(FractionStyle::Fraction, 8),
        ],
        vec![acres],
    );
    measure.y = vec![NumberFormat::new("km", 0.001).with_fraction(FractionStyle::Round, 1)];
    measure.angle = vec![NumberFormat::new("°", 1.0).with_fraction(FractionStyle::Truncate, 3)];
    measure.slope = vec![NumberFormat::new("%", 100.0)];
    measure.origin = Some([12.5, -3.25]);
    measure.y_to_x = Some(1000.0);
    measure
}

#[test]
fn measure_dictionaries_round_trip() {
    let viewport = Viewport::new([10.0, 90.0, 190.0, 20.125])
        .named("Plan — étage 2")
        .with_measure(every_entry());
    let bare = Viewport::new([0.0, 0.0, 5.0, 5.0]);

    let doc = plain();
    let mut editor = doc.editor();
    assert_eq!(add_viewport(&mut editor, 0, &viewport), Ok(0));
    assert_eq!(add_viewport(&mut editor, 0, &bare), Ok(1));

    for mode in MODES {
        let read = saved(&editor, mode);
        let page = read.page(0).expect("a page");
        assert_eq!(
            page.viewports(),
            [viewport.clone(), bare.clone()],
            "{mode:?}"
        );
        assert_eq!(read.page(1).expect("a page").viewports(), []);

        // Every key of the three tables is in the file, and no other.
        let keys = |path: &[&str]| keys(&read, &at(&read, path)).join(" ");
        assert_eq!(keys(&["VP", "[0]"]), "Type BBox Name Measure");
        assert_eq!(keys(&["VP", "[1]"]), "Type BBox");
        assert_eq!(
            keys(&["VP", "[0]", "Measure"]),
            "Type Subtype R X Y D A T S O CYX"
        );
        assert_eq!(
            keys(&["VP", "[0]", "Measure", "X", "[0]"]),
            "Type U C F D FD RT RD PS SS O"
        );
        assert_eq!(keys(&["VP", "[0]", "Measure", "D", "[0]"]), "Type U C");
        let kind = |path: &[&str], key: &[u8]| {
            let name = at(&read, path).get_name(read.cos().intern(key));
            let bytes = name.and_then(|name| read.cos().name_bytes(name));
            String::from_utf8_lossy(&bytes.expect("a name")).into_owned()
        };
        assert_eq!(kind(&["VP", "[0]"], b"Type"), "Viewport");
        assert_eq!(kind(&["VP", "[0]", "Measure"], b"Type"), "Measure");
        assert_eq!(kind(&["VP", "[0]", "Measure"], b"Subtype"), "RL");
        assert_eq!(
            kind(&["VP", "[0]", "Measure", "D", "[2]"], b"Type"),
            "NumberFormat"
        );
    }
}

/// A file whose first page has `vp` as its `/VP` and whose other objects are
/// `objects`, from object 5.
fn file(vp: &str, objects: &[String]) -> Vec<u8> {
    let mut out = format!(
        "%PDF-1.7\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /VP {vp} >>\nendobj\n\
4 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] /VP {vp} >>\nendobj\n"
    );
    for (index, object) in objects.iter().enumerate() {
        out.push_str(&format!("{} 0 obj\n{object}\nendobj\n", index + 5));
    }
    out.push_str(&format!(
        "trailer\n<< /Size {} /Root 1 0 R >>\n%%EOF\n",
        objects.len() + 5
    ));
    out.into_bytes()
}

/// The clause's own example of a measure (12.9, after Table 263), its `/X`
/// closed as the others are.
const EXAMPLE: &str = "<< /Type /Measure /Subtype /RL /R (1in = 0.1 mi)
    /X [ << /U (mi) /C .00139 /D 100000 >> ]
    /D [ << /U (mi) /C 1 >> << /U (ft) /C 5280 >> << /U (in) /C 12 /F /F /D 8 >> ]
    /A [ << /U (acres) /C 640 >> ] >>";

#[test]
fn a_files_viewports_read_as_it_states_them() {
    let doc = Document::open(file(
        "5 0 R",
        &[
            // One entry of each kind that is no viewport: a number, a box of
            // three numbers, no box at all.
            "[ 6 0 R 7 << /BBox [0 0 1] >> << /Name (no box) >> << /BBox [1 2 3 4] >> ]".to_owned(),
            "<< /BBox [10 90 90 7 0 R] /Measure 8 0 R /Name (Plan) >>".to_owned(),
            "10".to_owned(),
            EXAMPLE.to_owned(),
        ],
    ))
    .expect("opens");
    let viewports = doc.page(0).expect("a page").viewports();
    assert_eq!(viewports.len(), 2);
    assert_eq!(viewports[1], Viewport::new([1.0, 2.0, 3.0, 4.0]));

    let mut miles = NumberFormat::new("mi", 0.00139);
    miles.precision = Some(100_000);
    let example = RectilinearMeasure::new(
        "1in = 0.1 mi",
        vec![miles],
        vec![
            NumberFormat::new("mi", 1.0),
            NumberFormat::new("ft", 5280.0),
            NumberFormat::new("in", 12.0).with_fraction(FractionStyle::Fraction, 8),
        ],
        vec![NumberFormat::new("acres", 640.0)],
    );
    assert_eq!(
        viewports[0],
        Viewport::new([10.0, 90.0, 90.0, 10.0])
            .named("Plan")
            .with_measure(example)
    );
}

#[test]
fn a_measure_states_nothing_its_table_does_not_allow() {
    let measured = |measure: &str| {
        let page = format!("[ << /BBox [0 0 1 1] /Measure {measure} >> ]");
        let doc = Document::open(file(&page, &[])).expect("opens");
        let mut viewports = doc.page(0).expect("a page").viewports();
        viewports.swap_remove(0).measure
    };
    // No subtype is the default one (Table 261).
    let measure = measured("<< /R (1:1) /O [1 2 3] /CYX /One >>").expect("a measure");
    let drawing = measure.rectilinear().expect("a scale drawing");
    assert_eq!(drawing.ratio.as_deref(), Some("1:1"));
    assert_eq!((drawing.origin, drawing.y_to_x), (None, None));
    // A list holding something that is no number format is no list: the
    // formats after it go on from what it would have left.
    for list in [
        "<< /U (m) /C 1 >>",
        "[ << /U (m) /C 1 >> 5 ]",
        "[ << /U (m) /C 1 >> << /U (cm) >> ]",
        "[ << /U (m) /C 1 >> << /C 100 >> ]",
    ] {
        let measure = measured(&format!("<< /D {list} >>")).expect("a measure");
        assert_eq!(measure.rectilinear().expect("one").distance, [], "{list}");
    }
    // An entry stated as something else is an entry not stated.
    let measure = measured("<< /X [ << /U (m) /C 2 /F /Z /D (8) /FD 1 /RT 5 /O /S >> ] >>");
    let mut format = NumberFormat::new("m", 2.0);
    format.unit_place = Some(UnitPlace::After);
    assert_eq!(
        measure.expect("a measure").rectilinear().expect("one").x,
        [format]
    );
    // Another subtype is named and not taken apart.
    let other = measured("<< /Subtype /Polar /R (r) >>").expect("a measure");
    assert_eq!(other, Measure::Other("Polar".to_owned()));
    assert_eq!(other.rectilinear(), None);
    assert_eq!(measured("[ 5 ]"), None);
}

/// 12.9: *"starting with the last one and iterating in reverse, and the first
/// one whose BBox entry contains the point shall be chosen"*.
#[test]
fn the_viewport_of_a_point_is_the_last_that_holds_it() {
    let doc = Document::open(file(
        "[ << /BBox [0 0 80 80] /Name (under) >> << /BBox [90 60 40 40] /Name (over) >> ]",
        &[],
    ))
    .expect("opens");
    let page = doc.page(0).expect("a page");
    let at = |x, y| page.viewport_at(x, y).and_then(|viewport| viewport.name);
    assert_eq!(at(60.0, 50.0).as_deref(), Some("over"));
    assert_eq!(at(40.0, 40.0).as_deref(), Some("over"), "on its edge");
    assert_eq!(at(39.0, 50.0).as_deref(), Some("under"));
    assert_eq!(at(60.0, 70.0).as_deref(), Some("under"));
    assert_eq!(at(95.0, 50.0), None);
}

/// A viewport two pages name, holding entries no table lists, a measure
/// another object holds and one of that measure's entries wrong.
fn shared() -> Document {
    Document::open(file(
        "[ 5 0 R ]",
        &[
            "<< /BBox [0 0 80 80.0000005] /Name (Plan) /Measure 6 0 R /TINK_Note (kept) >>"
                .to_owned(),
            "<< /R (1:1) /X 7 0 R /D [ 5 ] /CYX 0.0000001234 /TINK_Scale 9 >>".to_owned(),
            "[ << /U (m) /C 1 /TINK_Unit /Kept >> ]".to_owned(),
        ],
    ))
    .expect("opens")
}

#[test]
fn setting_a_viewport_leaves_every_other_entry_as_it_stands() {
    let doc = shared();
    let page = doc.page(0).expect("a page");
    let mut viewport = page.viewports().swap_remove(0);

    // Set to what it is, nothing is written.
    let mut editor = doc.editor();
    assert_eq!(set_viewport(&mut editor, 0, 0, &viewport), Ok(()));
    assert!(!editor.is_dirty());

    // Another name: the measure stays the object it was, the box the numbers
    // the file states and the entry no table lists where it is. The measure
    // has no `/A` and a `/D` that is no list, and is not judged for it.
    viewport.name = Some("Site".to_owned());
    assert_eq!(set_viewport(&mut editor, 0, 0, &viewport), Ok(()));
    let read = saved_leniently(&editor);
    let entry = at(&read, &["VP", "[0]"]);
    assert_eq!(
        keys(&read, &entry),
        ["BBox", "Name", "Measure", "TINK_Note"]
    );
    assert_eq!(
        entry.get_ref(read.cos().intern(b"Measure")),
        Some(ObjRef::new(6, 0))
    );
    assert_eq!(
        read.page(0).expect("a page").viewports(),
        [viewport.clone()]
    );
    // The other page has the viewport the file gave it.
    let other = read.page(1).expect("a page").viewports();
    assert_eq!(other, doc.page(1).expect("a page").viewports());
    assert_eq!(other[0].name.as_deref(), Some("Plan"));

    // Another scale: the measure becomes the viewport's own, the entries it
    // says nothing new about still the file's, whatever is wrong with them.
    let Some(Measure::Rectilinear(measure)) = &mut viewport.measure else {
        panic!("a scale drawing");
    };
    measure.ratio = Some("1:2".to_owned());
    measure.y_to_x = None;
    assert_eq!(set_viewport(&mut editor, 0, 0, &viewport), Ok(()));
    let read = saved_leniently(&editor);
    let measure = at(&read, &["VP", "[0]", "Measure"]);
    assert_eq!(keys(&read, &measure), ["R", "X", "D", "TINK_Scale"]);
    assert_eq!(
        measure.get_ref(read.cos().intern(b"X")),
        Some(ObjRef::new(7, 0))
    );
    assert_eq!(
        read.page(0).expect("a page").viewports(),
        [viewport.clone()]
    );
    assert_eq!(read.page(1).expect("a page").viewports(), other);

    // None is no measure, and no name.
    viewport.measure = None;
    viewport.name = None;
    assert_eq!(set_viewport(&mut editor, 0, 0, &viewport), Ok(()));
    let read = saved_leniently(&editor);
    assert_eq!(
        keys(&read, &at(&read, &["VP", "[0]"])),
        ["BBox", "TINK_Note"]
    );
    assert_eq!(read.page(0).expect("a page").viewports(), [viewport]);
}

/// A rewrite reopened, for a document whose source is a hand-written file.
fn saved_leniently(editor: &DocumentEditor) -> Document {
    Document::open(editor.save(&WriteOptions {
        mode: WriteMode::Rewrite,
        ..WriteOptions::default()
    }))
    .expect("opens")
}

#[test]
fn a_viewport_is_taken_off_the_page_that_names_it() {
    let doc = Document::open(file(
        "5 0 R",
        &["[ (junk) << /BBox [0 0 1 1] >> << /BBox [0 0 2 2] >> ]".to_owned()],
    ))
    .expect("opens");
    let mut editor = doc.editor();
    assert_eq!(
        remove_viewport(&mut editor, 0, 2),
        Err(MeasureError::NoViewport)
    );
    assert!(!editor.is_dirty());
    assert_eq!(remove_viewport(&mut editor, 0, 0), Ok(()));
    let boxes = |doc: &Document, page: u32| -> Vec<[f64; 4]> {
        let page = doc.page(page).expect("a page");
        page.viewports().iter().map(|v| v.bbox).collect()
    };
    let read = saved_leniently(&editor);
    assert_eq!(boxes(&read, 0), [[0.0, 0.0, 2.0, 2.0]]);
    assert_eq!(boxes(&read, 1).len(), 2, "the shared array is the file's");

    // The entry goes with the last thing the array holds.
    let mut editor = plain().editor();
    let bare = Viewport::new([0.0, 0.0, 5.0, 5.0]);
    assert_eq!(add_viewport(&mut editor, 1, &bare), Ok(0));
    assert_eq!(remove_viewport(&mut editor, 1, 0), Ok(()));
    let read = saved_leniently(&editor);
    let page = read.editor().page_ref(1).expect("a page");
    let page = read.cos().get(page).expect("read");
    assert!(!keys(&read, page.as_dict().expect("a page")).contains(&"VP".to_owned()));
}

#[test]
fn an_object_carries_a_measure_of_its_own() {
    let mut builder = DocumentBuilder::new();
    builder.add_page(200.0, 100.0, |_| {});
    let doc = authored("an empty page", builder.finish());
    let mut editor = doc.editor();
    let mut line = Dict::new();
    for (key, value) in [
        (&b"Type"[..], Object::Name(editor.intern(b"Annot"))),
        (b"Subtype", Object::Name(editor.intern(b"Line"))),
        (
            b"Rect",
            Object::Array(vec![
                Object::Int(0),
                Object::Int(0),
                Object::Int(9),
                Object::Int(9),
            ]),
        ),
        (
            b"L",
            Object::Array(vec![
                Object::Int(1),
                Object::Int(1),
                Object::Int(8),
                Object::Int(8),
            ]),
        ),
    ] {
        line.insert(editor.intern(key), value);
    }
    let line = editor.add_annotation(0, line).expect("added");
    let form = editor
        .add_form(
            &FormXObject {
                bbox: [0.0, 0.0, 10.0, 10.0],
                matrix: None,
                group: None,
                content: b"0 0 10 10 re f",
            },
            Dict::new(),
        )
        .expect("added");
    assert!(editor
        .add_resource(0, b"XObject", b"Fm", Object::Ref(form))
        .is_some());

    let mut measured = Measured::default();
    measured.measure = Some(every_entry().into());
    for holder in [line, form] {
        assert_eq!(set_measured(&mut editor, holder, &measured), Ok(()));
    }
    for mode in MODES {
        let read = saved(&editor, mode);
        for holder in [line, form] {
            assert_eq!(read.measured(holder), Some(measured.clone()), "{mode:?}");
        }
        // The form still draws what it drew.
        assert_eq!(
            read.cos().stream_decoded(form).expect("decodes"),
            b"0 0 10 10 re f"
        );
        assert_eq!(read.measured(ObjRef::new(9_999, 0)), None);
    }

    // And off the file's own stream, whose data is not in the overlay.
    let read = saved(&editor, WriteMode::Rewrite);
    let mut editor = read.editor();
    assert_eq!(
        set_measured(&mut editor, form, &Measured::default()),
        Ok(())
    );
    let read = saved(&editor, WriteMode::Incremental);
    assert_eq!(read.measured(form), Some(Measured::default()));
    assert_eq!(read.measured(line), Some(measured));
    assert_eq!(
        read.cos().stream_decoded(form).expect("decodes"),
        b"0 0 10 10 re f"
    );
}

#[test]
fn what_the_tables_do_not_allow_is_refused_and_nothing_is_written() {
    // A page with a viewport nothing is wrong with, so that whatever is
    // refused is what is given.
    let mut editor = plain().editor();
    let sound = Viewport::new([5.0, 5.0, 6.0, 6.0]).with_measure(every_entry());
    assert_eq!(add_viewport(&mut editor, 0, &sound), Ok(0));
    let doc = saved(&editor, WriteMode::Rewrite);
    let mut editor = doc.editor();
    let boxed = |bbox| Viewport::new(bbox);
    let invalid = |key, fault| Err(MeasureError::Invalid { key, fault });
    let drawing = |change: &dyn Fn(&mut RectilinearMeasure)| {
        let mut measure = every_entry();
        change(&mut measure);
        boxed([0.0, 0.0, 1.0, 1.0]).with_measure(measure)
    };
    let format =
        |change: &dyn Fn(&mut NumberFormat)| drawing(&|measure| change(&mut measure.distance[2]));

    for (viewport, refusal) in [
        (
            boxed([0.0, 0.0, f64::NAN, 1.0]),
            invalid("BBox", Fault::NotFinite),
        ),
        (
            boxed([0.0, 1.0, 5.0, 1.0]),
            invalid("BBox", Fault::OutOfRange),
        ),
        (
            boxed([3.0, 1.0, 3.0, 2.0]),
            invalid("BBox", Fault::OutOfRange),
        ),
        (
            drawing(&|measure| measure.ratio = None),
            invalid("R", Fault::Missing),
        ),
        (
            drawing(&|measure| measure.x.clear()),
            invalid("X", Fault::Missing),
        ),
        (
            drawing(&|measure| measure.distance.clear()),
            invalid("D", Fault::Missing),
        ),
        (
            drawing(&|measure| measure.area.clear()),
            invalid("A", Fault::Missing),
        ),
        (
            drawing(&|measure| measure.origin = Some([0.0, f64::INFINITY])),
            invalid("O", Fault::NotFinite),
        ),
        (
            drawing(&|measure| measure.y_to_x = Some(f64::NAN)),
            invalid("CYX", Fault::NotFinite),
        ),
        (
            format(&|format| format.factor = f64::NEG_INFINITY),
            invalid("C", Fault::NotFinite),
        ),
        // A fraction's denominator is positive; a decimal's precision is a
        // multiple of ten as well, and a format naming no style is a decimal.
        (
            format(&|format| format.precision = Some(0)),
            invalid("D", Fault::OutOfRange),
        ),
        (
            format(&|format| format.fraction = Some(FractionStyle::Decimal)),
            invalid("D", Fault::OutOfRange),
        ),
        (
            format(&|format| format.fraction = None),
            invalid("D", Fault::OutOfRange),
        ),
        (
            boxed([0.0, 0.0, 1.0, 1.0]).with_measure(Measure::Other("Polar".to_owned())),
            invalid("Subtype", Fault::NotAllowed),
        ),
    ] {
        assert_eq!(
            add_viewport(&mut editor, 0, &viewport).map(|_| ()),
            refusal,
            "added"
        );
        assert_eq!(set_viewport(&mut editor, 0, 0, &viewport), refusal, "set");
        assert!(!editor.is_dirty());
        let message = refusal.expect_err("a refusal").to_string();
        assert!(message.starts_with('/'), "{message}");
    }

    let doc = shared();
    let mut editor = doc.editor();
    let bare = boxed([0.0, 0.0, 1.0, 1.0]);
    let mut cut = bare.clone();
    cut.incomplete = true;
    let mut cut_measure = Measured::default();
    cut_measure.incomplete = true;
    let refusals = [
        add_viewport(&mut editor, 2, &bare).map(|_| ()),
        set_viewport(&mut editor, 2, 0, &bare),
        remove_viewport(&mut editor, 2, 0),
        set_viewport(&mut editor, 0, 1, &bare),
        remove_viewport(&mut editor, 0, 1),
        add_viewport(&mut editor, 0, &cut).map(|_| ()),
        set_viewport(&mut editor, 0, 0, &cut),
        set_measured(&mut editor, ObjRef::new(6, 0), &cut_measure),
        // Object 7 is an array, and there is no object 90.
        set_measured(&mut editor, ObjRef::new(7, 0), &Measured::default()),
        set_measured(&mut editor, ObjRef::new(90, 0), &Measured::default()),
    ];
    assert_eq!(
        refusals,
        [
            Err(MeasureError::NoPage),
            Err(MeasureError::NoPage),
            Err(MeasureError::NoPage),
            Err(MeasureError::NoViewport),
            Err(MeasureError::NoViewport),
            Err(MeasureError::Incomplete),
            Err(MeasureError::Incomplete),
            Err(MeasureError::Incomplete),
            Err(MeasureError::NoObject),
            Err(MeasureError::NoObject),
        ]
    );
    assert!(!editor.is_dirty());
}

/// **One shared scale, copied once per viewport, is an amplification**, and
/// `MAX_MEASURE_BYTES` is what bounds it: 4 096 entries naming one viewport
/// whose measure's `/R` is 64 KiB ask for 256 MiB from a file of 90 KB. The
/// listing copies within the budget, marks every viewport it cut, and lists
/// every viewport, with the box, which is no copy.
#[test]
fn a_viewport_listing_spends_one_budget_and_says_what_it_cut() {
    let entries = 4_096;
    let scale = 64 << 10;
    let bytes = file(
        &format!("[ {}]", "5 0 R ".repeat(entries)),
        &[
            "<< /BBox [0 0 9 9] /Name (Plan) /Measure 6 0 R >>".to_owned(),
            format!("<< /R ({}) >>", "a".repeat(scale)),
        ],
    );
    assert!(bytes.len() < 120_000, "a file of {} bytes", bytes.len());
    let doc = Document::open(bytes).expect("opens");
    let viewports = doc.page(0).expect("a page").viewports();
    assert_eq!(viewports.len(), entries, "every viewport is listed");
    let held: usize = viewports
        .iter()
        .map(|viewport| {
            let ratio = viewport.measure.as_ref().and_then(Measure::rectilinear);
            let ratio = ratio.and_then(|measure| measure.ratio.as_ref());
            viewport.name.as_ref().map_or(0, String::len) + ratio.map_or(0, String::len)
        })
        .sum();
    assert!(held <= MAX_MEASURE_BYTES, "{held} bytes held");
    // A whole entry costs its name, the measure and its scale.
    let whole = "Plan".len() + std::mem::size_of::<RectilinearMeasure>() + scale;
    let complete = viewports.iter().take_while(|v| !v.incomplete).count();
    assert_eq!(complete, MAX_MEASURE_BYTES / whole);
    let cut = &viewports[complete..];
    assert!(cut.iter().all(|viewport| viewport.incomplete));
    assert!(cut
        .iter()
        .all(|viewport| viewport.bbox == [0.0, 0.0, 9.0, 9.0]));
}

/// A drawing at one inch to nine feet, eight units to the foot: lengths in feet and
/// inches, areas in square feet, angles in degrees and minutes, slopes in per cent.
fn nine_feet_to_the_inch() -> RectilinearMeasure {
    let inches = NumberFormat::new("in", 12.0).with_fraction(FractionStyle::Fraction, 8);
    let mut measure = RectilinearMeasure::new(
        "1 in = 9 ft",
        vec![NumberFormat::new("ft", 0.125).with_fraction(FractionStyle::Decimal, 1000)],
        vec![NumberFormat::new("ft", 1.0), inches],
        vec![NumberFormat::new("sq ft", 1.0)],
    );
    let mut percent = NumberFormat::new("%", 100.0).with_fraction(FractionStyle::Decimal, 10);
    percent.before_unit = Some(String::new());
    measure.slope = vec![percent];
    let tight = |unit: &str, factor: f64| {
        let mut format = NumberFormat::new(unit, factor).with_fraction(FractionStyle::Round, 1);
        format.before_unit = Some(String::new());
        format
    };
    measure.angle = vec![tight("°", 1.0), tight("′", 60.0)];
    measure
}

/// What `annotations` measure on a page of `width` by `height` whose viewports are
/// `viewports`, saved and read again: each with what its length and its area are written
/// as, or why they are not.
fn measured_on(
    viewports: &[Viewport],
    annotations: &[Annotation],
) -> Vec<[Result<String, Unmeasured>; 2]> {
    let mut builder = DocumentBuilder::new();
    builder.add_page(600.0, 400.0, |_| {});
    let doc = authored("an empty page", builder.finish());
    let mut editor = doc.editor();
    for viewport in viewports {
        add_viewport(&mut editor, 0, viewport).expect("a viewport");
    }
    for annotation in annotations {
        annotate::add(&mut editor, 0, annotation).expect("an annotation");
    }
    let read = saved(&editor, WriteMode::Rewrite);
    let page = read.page(0).expect("a page");
    let listed = page.annotations();
    assert_eq!(listed.len(), annotations.len());
    let written = |measured: Result<Measurement, Unmeasured>| measured.map(|it| it.text);
    let each = listed
        .iter()
        .enumerate()
        .map(|(index, annotation)| match page.scale_of(index) {
            Ok(scale) => [
                written(scale.length_of(annotation)),
                written(scale.area_of(annotation)),
            ],
            Err(why) => [Err(why.clone()), Err(why)],
        });
    each.collect()
}

/// The exit of AN-09.2: each shape is drawn so that what it measures at eight units to
/// the foot is worked out by hand.
#[test]
fn a_known_scale_gives_known_lengths_and_areas() {
    let whole = Viewport::new([0.0, 0.0, 600.0, 400.0]).with_measure(nine_feet_to_the_inch());
    let mut inset = Annotation::square((36.0, 38.0, 212.0, 150.0));
    let mut round = Annotation::circle((300.0, 40.0, 380.0, 120.0));
    for (shape, by) in [(&mut inset, [4.0, 10.0, 12.0, 2.0]), (&mut round, [0.0; 4])] {
        match &mut shape.payload {
            AnnotationPayload::Shape {
                rect_differences, ..
            } => *rect_differences = Some(by),
            other => panic!("{other:?}"),
        }
    }
    // Under a parabola: a cubic whose control points are two thirds of the way from its
    // ends to the point (460, 320) its tangents meet at.
    let arch = [
        PathSegment::MoveTo { x: 400.0, y: 200.0 },
        PathSegment::CurveTo {
            x1: 440.0,
            y1: 280.0,
            x2: 480.0,
            y2: 280.0,
            x3: 520.0,
            y3: 200.0,
        },
    ];
    let along = |mut annotation: Annotation| {
        *annotation.path_mut().expect("a path") = arch.to_vec();
        annotation
    };
    let points = [(400.0, 200.0), (520.0, 200.0)];
    let bow_tie = [(20.0, 200.0), (180.0, 320.0), (180.0, 200.0), (20.0, 320.0)];

    let cases: [(&str, Annotation, &str, Option<&str>); 10] = [
        // Three, four and five hundred units.
        (
            "a line",
            Annotation::line((40.0, 30.0), (340.0, 30.0)),
            "37 ft 6 in",
            None,
        ),
        (
            "a slanted one",
            Annotation::line((340.0, 380.0), (100.0, 60.0)),
            "50 ft",
            None,
        ),
        // A hundred units and a third of them, 16 ft 8 in.
        (
            "a line of a fraction",
            Annotation::line((10.0, 10.0), (10.0, 10.0 + 400.0 / 3.0 + 0.25)),
            "16 ft 8 3/8 in",
            None,
        ),
        // A hundred, fifty and twenty-five.
        (
            "a polyline",
            Annotation::polyline(&[
                (100.0, 100.0),
                (200.0, 100.0),
                (200.0, 150.0),
                (185.0, 170.0),
            ]),
            "21 ft 10 1/2 in",
            None,
        ),
        // Its legs are thirty and forty feet, and its long side is fifty.
        (
            "a polygon",
            Annotation::polygon(&[(20.0, 20.0), (260.0, 20.0), (20.0, 340.0)]),
            "120 ft",
            Some("600 sq ft"),
        ),
        // What it goes round one way is what it goes round the other.
        (
            "a bow tie",
            Annotation::polygon(&bow_tie),
            "80 ft",
            Some("0 sq ft"),
        ),
        // A hundred and sixty by a hundred, inside what `/RD` says.
        ("a square", inset, "65 ft", Some("250 sq ft")),
        // Ten feet across.
        ("a circle", round, "31 ft 5 in", Some("78.54 sq ft")),
        // Two thirds of the box of a hundred and twenty by sixty that it fills; and as long
        // as half the root of 72 000 and thirty times the logarithm of 2 and the root of 5.
        (
            "an arch",
            along(Annotation::polygon(&points)),
            "37 ft 2 1/4 in",
            Some("75 sq ft"),
        ),
        (
            "a curve",
            along(Annotation::polyline(&points)),
            "22 ft 2 1/4 in",
            None,
        ),
    ];
    let shapes: Vec<Annotation> = cases.iter().map(|(_, shape, ..)| shape.clone()).collect();
    let measured = measured_on(&[whole], &shapes);
    for ((what, _, length, area), measured) in cases.iter().zip(measured) {
        let area = area.map(str::to_owned).ok_or(Unmeasured::NothingThere);
        assert_eq!(measured, [Ok((*length).to_owned()), area], "{what}");
    }
}

/// A drawing whose lengths are `unit`s, of `factor` to a unit of the page, and nothing
/// more.
fn drawing_in(unit: &str, factor: f64) -> RectilinearMeasure {
    let one = |factor| vec![NumberFormat::new(unit, factor)];
    RectilinearMeasure::new("to scale", one(factor), one(1.0), one(1.0))
}

/// 12.9: a measurement goes by the viewport its first point is in, the last in the array
/// of those that hold it, and an annotation's own measure comes before any.
#[test]
fn the_first_point_says_by_which_scale() {
    let viewports = [
        Viewport::new([0.0, 0.0, 300.0, 200.0]).with_measure(drawing_in("ft", 0.5)),
        Viewport::new([100.0, 50.0, 200.0, 150.0]).with_measure(drawing_in("m", 0.1)),
        Viewport::new([180.0, 130.0, 220.0, 170.0]),
    ];
    let (outer, inner, bare) = ((10.0, 100.0), (110.0, 100.0), (190.0, 140.0));
    let lines = [
        Annotation::line(outer, inner),
        Annotation::line(inner, outer),
        Annotation::line(bare, outer),
        Annotation::line((400.0, 100.0), inner),
        Annotation::square((110.0, 60.0, 190.0, 100.0)),
        Annotation::text((110.0, 60.0, 130.0, 80.0), "no shape"),
    ];
    let measured = measured_on(&viewports, &lines);
    let lengths: Vec<_> = measured.into_iter().map(|[length, _]| length).collect();
    let text = |text: &str| Ok(text.to_owned());
    assert_eq!(
        lengths,
        [
            text("50 ft"),
            text("10 m"),
            // The one over both says nothing, and none is asked in its place.
            Err(Unmeasured::NoMeasure),
            Err(Unmeasured::NoMeasure),
            text("24 m"),
            Err(Unmeasured::NothingThere),
        ]
    );

    // The same lines with a measure of their own.
    let doc = plain();
    let mut editor = doc.editor();
    let turned = Viewport::new([200.0, 0.0, 0.0, 100.0]).with_measure(drawing_in("ft", 0.5));
    add_viewport(&mut editor, 0, &turned).expect("a viewport");
    for (at, from) in [(20.0, 30.0), (10.0, 90.0)].into_iter().enumerate() {
        let line = Annotation::line(from, (110.0, 30.0));
        let added = annotate::add(&mut editor, 0, &line).expect("a line");
        if at == 0 {
            let mut own = Measured::default();
            own.measure = Some(drawing_in("km", 2.0).into());
            set_measured(&mut editor, added, &own).expect("its own");
        }
    }
    let read = saved(&editor, WriteMode::Incremental);
    let page = read.page(0).expect("a page");
    let scale = |index| page.scale_of(index).expect("a scale");
    assert_eq!(scale(0).measure, drawing_in("km", 2.0));
    assert_eq!(scale(1).measure, drawing_in("ft", 0.5));
    // The way the axes run is the region's, whoever says the scale: `x` runs up.
    for index in [0, 1] {
        assert_eq!(scale(index).axes, Axes::Quarter);
    }
    assert_eq!(page.scale_of(2), Err(Unmeasured::NothingThere));
    assert_eq!(page.scale_at(20.0, 30.0), Ok(scale(1)));
    assert_eq!(page.scale_at(20.0, 300.0), Err(Unmeasured::NoMeasure));
}

/// Along axes that are turned, and that differ: `x` is metres, of which a unit of the
/// page is a half, and `y` seconds, of which it is two.
#[test]
fn axes_are_measured_along_as_the_viewport_turns_them() {
    let mut measure = drawing_in("m", 0.5);
    measure.y = vec![NumberFormat::new("s", 2.0)];
    measure.slope = vec![NumberFormat::new("s/m", 1.0)];
    measure.angle = vec![NumberFormat::new("deg", 1.0)];
    let (from, to) = ((50.0, 50.0), (62.0, 58.0));
    let read = |measured: Result<Measurement, Unmeasured>| {
        let measured = measured.unwrap_or_else(|why| panic!("{why}"));
        (measured.value, measured.text)
    };
    let say = |value: f64, text: &str| (value, text.to_owned());
    for (bbox, axes, x, y, slope) in [
        // To the right 12, up 8.
        (
            [0.0, 0.0, 200.0, 100.0],
            Axes::Upright,
            say(6.0, "6 m"),
            say(16.0, "16 s"),
            16.0 / 6.0,
        ),
        // `x` up, `y` to the left.
        (
            [200.0, 0.0, 0.0, 100.0],
            Axes::Quarter,
            say(4.0, "4 m"),
            say(-24.0, "-24 s"),
            -6.0,
        ),
        (
            [200.0, 100.0, 0.0, 0.0],
            Axes::Half,
            say(-6.0, "-6 m"),
            say(-16.0, "-16 s"),
            16.0 / 6.0,
        ),
        // `x` down, `y` to the right.
        (
            [0.0, 100.0, 200.0, 0.0],
            Axes::ThreeQuarters,
            say(-4.0, "-4 m"),
            say(24.0, "24 s"),
            -6.0,
        ),
    ] {
        let viewport = Viewport::new(bbox).with_measure(measure.clone());
        let doc = plain();
        let mut editor = doc.editor();
        add_viewport(&mut editor, 0, &viewport).expect("a viewport");
        let doc = saved(&editor, WriteMode::Rewrite);
        let scale = doc.page(0).expect("a page").scale_at(from.0, from.1);
        let mut scale = scale.expect("a scale");
        assert_eq!((viewport.axes(), scale.axes), (axes, axes));
        assert_eq!(read(scale.change_in_x(from, to)), x, "{axes:?}");
        assert_eq!(read(scale.change_in_y(from, to)), y, "{axes:?}");
        assert_eq!(read(scale.slope(from, to)).0, slope, "{axes:?}");

        // A second has no length, so nothing else is measured without what makes metres
        // of it.
        let across = (from.0 + 10.0, from.1);
        for refused in [
            scale.distance(&[from, to]),
            scale.area(&[from, to, across]),
            scale.angle(to, from, across),
        ] {
            assert_eq!(refused, Err(Unmeasured::AxesDiffer), "{axes:?}");
        }
        scale.measure.y_to_x = Some(0.25);
        // Upright now both ways, a unit of the page being half a metre: 6 by 4.
        let (length, _) = read(scale.distance(&[from, to]));
        assert!((length - 52.0_f64.sqrt()).abs() < 1e-12, "{length}");
        assert_eq!(read(scale.area(&[from, to, across])), say(10.0, "10 m"));
        let corner = [(50.0, 58.0), from, across];
        assert_eq!(
            read(scale.angle(corner[0], corner[1], corner[2])).1,
            "90 deg"
        );
        let (slant, _) = read(scale.angle(to, from, across));
        assert!((slant - (8.0_f64 / 12.0).atan().to_degrees()).abs() < 1e-9);
    }

    let scale = Scale::new(measure, Axes::Upright);
    assert_eq!(scale.slope(from, (50.0, 90.0)), Err(Unmeasured::NoNumber));
    assert_eq!(scale.slope(from, from), Err(Unmeasured::NoNumber));
    let mut alike = Scale::new(drawing_in("m", 0.5), Axes::Upright);
    let corner = (50.0, 90.0);
    assert_eq!(
        alike.angle(corner, from, to),
        Err(Unmeasured::NoFormats("T"))
    );
    alike.measure.angle = vec![NumberFormat::new("deg", 1.0)];
    assert_eq!(alike.angle(from, from, to), Err(Unmeasured::NothingThere));
    assert_eq!(alike.slope(from, to), Err(Unmeasured::NoFormats("S")));
    assert_eq!(alike.distance(&[from]), Err(Unmeasured::NothingThere));
    assert_eq!(alike.area(&[]), Err(Unmeasured::NothingThere));
}

/// What a file does not say as Table 262 has it is no scale, and the reason says what.
#[test]
fn a_scale_that_is_not_said_is_refused() {
    let one = "[ << /U (m) /C 1 >> ]";
    let long = format!("/R (1:1) /X {one} /D {one} /A {one}");
    let with = |entries: &str| format!("<< /Subtype /RL {long} {entries} >>");
    let no_formats = |key| Err(Unmeasured::NoFormats(key));
    for (measure, distance) in [
        (with(""), Ok(5.0)),
        (with("/Y null"), Ok(5.0)),
        (with("/Y [ << /U (s) /C 1 >> ] /CYX 1"), Ok(5.0)),
        (
            with("/Y [ << /U (s) /C 1 >> ]"),
            Err(Unmeasured::AxesDiffer),
        ),
        (
            with("/Y [ << /U (s) /C 1 >> ] /CYX /One"),
            Err(Unmeasured::AxesDiffer),
        ),
        // One that is no list of formats does not say that the axes are alike.
        (with("/Y [ << /U (s) >> ] /CYX 1"), no_formats("Y")),
        (with("/Y []"), no_formats("Y")),
        (with("").replace("/X [", "/XX ["), no_formats("X")),
        (with("").replace("/D [", "/DD ["), no_formats("D")),
        // Nothing is made of nothing, or of less.
        (
            with("").replace("/X [ << /U (m) /C 1", "/X [ << /U (m) /C 0"),
            no_formats("X"),
        ),
        (
            with("").replace("/D [ << /U (m) /C 1", "/D [ << /U (m) /C -1"),
            no_formats("D"),
        ),
        (
            "<< /Subtype /GEO /GPTS [0 0 1 1] >>".to_owned(),
            Err(Unmeasured::NotAScaleDrawing("GEO".to_owned())),
        ),
        ("7".to_owned(), Err(Unmeasured::NoMeasure)),
    ] {
        let page = format!("[ << /BBox [0 0 100 100] /Measure {measure} >> ]");
        let doc = Document::open(file(&page, &[])).expect("opens");
        let scale = doc.page(0).expect("a page").scale_at(10.0, 10.0);
        let measured = scale.and_then(|scale| scale.distance(&[(10.0, 10.0), (13.0, 14.0)]));
        assert_eq!(measured.map(|it| it.value), distance, "{measure}");
    }
    let beyond = Document::open(file("[ << /BBox [0 0 1 1] >> 6 ]", &[])).expect("opens");
    let page = beyond.page(0).expect("a page");
    assert_eq!(page.scale_at(0.5, 0.5), Err(Unmeasured::NoMeasure));
    assert_eq!(page.scale_at(2.0, 2.0), Err(Unmeasured::NoMeasure));
}

/// A page of 600 by 400 whose left part is a drawing at eight units to the foot, with
/// `annotations` on it.
fn plan_with(annotations: &[Annotation]) -> (Document, Vec<ObjRef>) {
    let mut builder = DocumentBuilder::new();
    builder.add_page(600.0, 400.0, |_| {});
    let doc = authored("an empty page", builder.finish());
    let mut editor = doc.editor();
    let plan = Viewport::new([0.0, 0.0, 400.0, 400.0]).with_measure(nine_feet_to_the_inch());
    add_viewport(&mut editor, 0, &plan).expect("a viewport");
    let added = annotations.iter();
    let added = added.map(|annotation| annotate::add(&mut editor, 0, annotation).expect("added"));
    let added = added.collect();
    (saved(&editor, WriteMode::Rewrite), added)
}

/// `annotation` with `text` for its contents.
fn saying(annotation: &Annotation, text: &str) -> Annotation {
    let mut annotation = annotation.clone();
    annotation.contents = Some(text.to_owned());
    annotation
}

/// The exit of AN-09.3: a dimension of each intent says what the shapes of
/// [`a_known_scale_gives_known_lengths_and_areas`] measure, in its look as in its
/// `/Contents`, and nothing else on the page is changed.
#[test]
fn dimension_captions_show_their_measurement() {
    let line = Annotation::line((40.0, 30.0), (340.0, 30.0));
    let wall = [
        (100.0, 100.0),
        (200.0, 100.0),
        (200.0, 150.0),
        (185.0, 170.0),
    ];
    let floor = [(20.0, 20.0), (260.0, 20.0), (20.0, 340.0)];
    let away = Annotation::line((410.0, 30.0), (590.0, 30.0)).dimension();

    // It said something else before, in rich text too; and one is a dimension line that
    // shows no caption.
    let mut stale = saying(&Annotation::polyline(&wall).dimension(), "before");
    stale.rich_text = Some(RichText::Text(
        "<body xmlns=\"http://www.w3.org/1999/xhtml\"><p>before</p></body>".into(),
    ));
    let mut bare = line.clone().dimension();
    match &mut bare.payload {
        AnnotationPayload::Line { caption, .. } => *caption = false,
        other => panic!("{other:?}"),
    }

    let shapes = [
        line.clone().dimension(),
        stale,
        Annotation::polygon(&floor).dimension(),
        // On no viewport; and there with a measure of its own.
        saying(&away, "unknown"),
        saying(&away, "unknown"),
        // No dimension, whatever it says.
        saying(&line, "a comment"),
        bare,
    ];
    let (doc, added) = plan_with(&shapes);
    let mut editor = doc.editor();
    let mut own = Measured::default();
    own.measure = Some(drawing_in("km", 2.0).into());
    set_measured(&mut editor, added[4], &own).expect("its own");
    // The page holds the polygon in place.
    let page = editor.page_ref(0).expect("a page");
    let mut dict = at(&doc, &[]);
    let annots = editor.intern(b"Annots");
    let mut list = match dict.get(annots) {
        Some(Object::Array(list)) => list.clone(),
        other => panic!("{other:?}"),
    };
    list[2] = editor.get(added[2]).expect("the polygon");
    dict.insert(annots, Object::Array(list));
    editor.put(page, Object::Dict(dict));

    let said = caption_dimensions(&mut editor, 0).expect("a page");
    let said = said.into_iter();
    let said = said.map(|said| (said.index, said.measured.map(|measured| measured.text)));
    let said: Vec<_> = said.collect();
    let text = |text: &str| Ok(text.to_owned());
    let away = Err(CaptionError::Unmeasured(Unmeasured::NoMeasure));
    assert_eq!(
        said,
        [
            (0, text("37 ft 6 in")),
            (1, text("21 ft 10 1/2 in")),
            (2, text("600 sq ft")),
            (3, away),
            (4, text("360 km")),
            (6, text("37 ft 6 in")),
        ]
    );

    // What each says now, and what is written on the page where it is.
    let shows = [
        ("37 ft 6 in", true),
        ("21 ft 10 1/2 in", true),
        ("600 sq ft", true),
        ("unknown", true),
        ("360 km", true),
        ("a comment", false),
        ("37 ft 6 in", true),
    ];
    // The same shapes, their captions written by hand.
    let by_hand = shapes.iter().zip(shows).map(|(shape, (says, _))| {
        let mut shape = saying(shape, says);
        shape.rich_text = None;
        match shape.is_dimension() {
            true => shape.dimension(),
            false => shape,
        }
    });
    let (by_hand, _) = plan_with(&by_hand.collect::<Vec<_>>());
    let by_hand = by_hand.page(0).expect("a page");
    let mut captioned = doc;
    for mode in MODES {
        let read = saved(&editor, mode);
        let page = read.page(0).expect("a page");
        let listed = page.annotations();
        assert_eq!(listed.len(), shows.len());
        for (index, (says, is_shown)) in shows.into_iter().enumerate() {
            let annotation = &listed[index];
            assert_eq!(annotation.contents.as_deref(), Some(says), "{mode:?}");
            assert_eq!(annotation.rich_text, None, "{says}");
            let written = page.annotation_text(index).expect("it draws");
            let expected = if is_shown { says } else { "" };
            assert_eq!(written.plain_text().trim(), expected, "{mode:?}");
            let picture = |page: &Page| {
                let options = RenderOptions::at_dpi(144.0);
                let picture = page.render_annotation(index, &options).expect("it draws");
                (picture.width, picture.height, picture.data)
            };
            assert!(picture(&page) == picture(&by_hand), "{says}, {mode:?}");
        }
        captioned = read;
    }

    // One that says so already is not written again, on the page or by itself.
    let mut editor = captioned.editor();
    let listed = captioned.page(0).expect("a page").annotations();
    let again = caption_dimensions(&mut editor, 0).expect("a page");
    assert_eq!(again.len(), 6);
    let reference = |index: usize| listed[index].reference.expect("an object");
    for said in again {
        let measured = caption_dimension(&mut editor, reference(said.index));
        assert_eq!(measured, said.measured);
    }
    let nobody = ObjRef::new(9999, 0);
    for (reference, why) in [
        (reference(5), CaptionError::NotADimension),
        (nobody, CaptionError::Annotate(AnnotateError::NoAnnotation)),
    ] {
        assert_eq!(caption_dimension(&mut editor, reference), Err(why));
    }
    assert_eq!(
        caption_dimensions(&mut editor, 1),
        Err(AnnotateError::NoPage)
    );
    assert!(!editor.is_dirty());

    // At another scale, one that is asked for says the new one, and the others wait.
    let metres = Viewport::new([0.0, 0.0, 400.0, 400.0]).with_measure(drawing_in("m", 0.1));
    set_viewport(&mut editor, 0, 0, &metres).expect("the viewport");
    let measured = caption_dimension(&mut editor, reference(0)).expect("it is measured");
    assert_eq!((measured.value, &*measured.text), (30.0, "30 m"));
    let read = saved(&editor, WriteMode::Incremental);
    let listed = read.page(0).expect("a page").annotations();
    let says = |index: usize| listed[index].contents.as_deref();
    assert_eq!([says(0), says(6)], [Some("30 m"), Some("37 ft 6 in")]);
}
