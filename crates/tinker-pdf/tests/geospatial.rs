//! Maps (ISO 32000-2 12.10): their dictionaries read and written, and the
//! places a page's points show.

use tinker_pdf::geo::{
    AngularUnit, AreaUnit, CoordinateSystem, DisplayUnits, GeoError, GeoMeasure, LinearUnit,
    PointAxis, PointData, Registration, SystemKind,
};
use tinker_pdf::measure::{
    add_viewport, set_measured, set_viewport, Fault, Measure, MeasureError, Measured, NumberFormat,
    RectilinearMeasure, Viewport, MAX_MEASURE_BYTES,
};
use tinker_pdf::{
    DeveloperExtension, Dict, Document, DocumentEditor, ObjRef, WriteMode, WriteOptions,
};

mod written_support;
use written_support::authored;

const MODES: [WriteMode; 2] = [WriteMode::Incremental, WriteMode::Rewrite];

const GEOGRAPHIC: &str = r#"GEOGCS["WGS 84",DATUM["WGS_1984",SPHEROID["WGS 84",6378137,298.257223563]],PRIMEM["Greenwich",0],UNIT["degree",0.0174532925199433]]"#;

const PROJECTED: &str = r#"PROJCS["WGS 84 / UTM zone 31N",GEOGCS["WGS 84",DATUM["WGS_1984",SPHEROID["WGS 84",6378137,298.257223563]],PRIMEM["Greenwich",0],UNIT["degree",0.0174532925199433]],PROJECTION["Transverse_Mercator"],PARAMETER["latitude_of_origin",0],PARAMETER["central_meridian",3],PARAMETER["scale_factor",0.9996],PARAMETER["false_easting",500000],PARAMETER["false_northing",0],UNIT["metre",1]]"#;

const IMAGE: ObjRef = ObjRef::new(5, 0);
const FORM: ObjRef = ObjRef::new(6, 0);
const LINE: ObjRef = ObjRef::new(7, 0);
const SCENE: ObjRef = ObjRef::new(8, 0);
const MEDIA: ObjRef = ObjRef::new(9, 0);

/// A file that declares `version`, with one of everything a map can be told
/// of: a viewport, [`IMAGE`], [`FORM`], [`LINE`], [`SCENE`] and [`MEDIA`].
/// `flat`, `points` and `scene` are the measure, the list of places and the
/// measure of a scene each is given, as object 10, 11 and 12; `null` for none.
fn atlas(version: &str, flat: &str, points: &str, scene: &str) -> Vec<u8> {
    format!(
        "%PDF-{version}\n\
1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n\
3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100]\n\
   /Resources << /XObject << /Im 5 0 R /Fm 6 0 R >> >> /Contents 4 0 R /Annots [7 0 R 8 0 R 9 0 R]\n\
   /VP [ << /Type /Viewport /BBox [10 10 110 60] /Measure 10 0 R /PtData 11 0 R >> ] >>\nendobj\n\
4 0 obj\n<< /Length 41 >>\nstream\nq 9 0 0 9 1 1 cm /Im Do Q q /Fm Do Q     \nendstream\nendobj\n\
5 0 obj\n<< /Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray\n\
   /BitsPerComponent 8 /Length 1 /Measure 10 0 R /PtData 11 0 R >>\nstream\n0\nendstream\nendobj\n\
6 0 obj\n<< /Type /XObject /Subtype /Form /BBox [0 0 10 10] /Resources << >> /Length 14\n\
   /Measure 10 0 R /PtData 11 0 R >>\nstream\n0 0 10 10 re f\nendstream\nendobj\n\
7 0 obj\n<< /Type /Annot /Subtype /Line /Rect [0 0 9 9] /L [1 1 8 8] /Measure 10 0 R >>\nendobj\n\
8 0 obj\n<< /Type /Annot /Subtype /3D /Rect [20 0 29 9] /GEO 12 0 R >>\nendobj\n\
9 0 obj\n<< /Type /Annot /Subtype /RichMedia /Rect [40 0 49 9] /GEO 12 0 R >>\nendobj\n\
10 0 obj\n{flat}\nendobj\n\
11 0 obj\n{points}\nendobj\n\
12 0 obj\n{scene}\nendobj\n\
trailer\n<< /Size 13 /Root 1 0 R >>\n%%EOF\n"
    )
    .into_bytes()
}

/// The same with no map anywhere in it.
fn blank(version: &str) -> Document {
    Document::open(atlas(version, "null", "null", "null")).expect("opens")
}

/// The dictionary `path` leads to from `object`, each step a key of a
/// dictionary or, as `[n]`, a place in an array.
#[track_caller]
fn at(doc: &Document, object: ObjRef, path: &[&str]) -> Dict {
    let cos = doc.cos();
    let mut object = cos.get(object).expect("read");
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

/// The keys of the dictionary `path` leads to, in its order.
#[track_caller]
fn keys(doc: &Document, object: ObjRef, path: &[&str]) -> String {
    at(doc, object, path)
        .iter()
        .map(|(key, _)| {
            let bytes = doc.cos().name_bytes(*key).expect("a name");
            String::from_utf8_lossy(&bytes).into_owned()
        })
        .collect::<Vec<String>>()
        .join(" ")
}

/// What `editor` saves in `mode`, reopened.
#[track_caller]
fn saved(editor: &DocumentEditor, mode: WriteMode) -> Document {
    Document::open(editor.save(&WriteOptions {
        mode,
        ..WriteOptions::default()
    }))
    .expect("opens")
}

/// A map that states every entry of its table.
fn every_entry() -> GeoMeasure {
    let mut system = CoordinateSystem::from_text(SystemKind::Projected, PROJECTED);
    system.epsg = Some(32_631);
    let mut map = GeoMeasure::new(
        system,
        vec![
            [450_000.0, 5_650_000.0],
            [450_000.0, 5_655_000.5],
            [460_000.0, 5_655_000.0],
        ],
        vec![[0.0, 0.0], [0.0, 1.0], [1.0, 1.0]],
    );
    map.bounds = vec![[0.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, 0.25]];
    map.display_system = Some(CoordinateSystem::from_text(
        SystemKind::Geographic,
        GEOGRAPHIC,
    ));
    map.display_units = Some(DisplayUnits::new(
        LinearUnit::SurveyFoot,
        AreaUnit::Acre,
        AngularUnit::Grad,
    ));
    map.matrix = Some([
        10_000.0,
        0.0,
        0.0,
        0.0,
        5_000.0,
        0.0,
        0.0,
        0.0,
        1.0,
        450_000.0,
        5_650_000.0,
        0.0,
    ]);
    map
}

/// The same as a file states it.
fn every_entry_stated() -> String {
    format!(
        "<< /Type /Measure /Subtype /GEO /Bounds [0 0 0 1 1 1 1 0.25]\n\
         /GCS << /Type /PROJCS /EPSG 32631 /WKT ({PROJECTED}) >>\n\
         /DCS << /Type /GEOGCS /WKT ({GEOGRAPHIC}) >> /PDU [/USFT /A /GRD]\n\
         /GPTS [450000 5650000 450000 5655000.5 460000 5655000] /LPTS [0 0 0 1 1 1]\n\
         /PCSM [10000 0 0 0 5000 0 0 0 1 450000 5650000 0] >>"
    )
}

fn places() -> PointData {
    PointData::new(
        vec![
            PointAxis::Latitude,
            PointAxis::Longitude,
            PointAxis::Altitude,
        ],
        vec![vec![51.0, 2.25, 14.0], vec![51.03, 2.375, -3.5]],
    )
}

const PLACES_STATED: &str = "<< /Type /PtData /Subtype /Cloud /Names [/LAT /LON /ALT]\n\
    /XPTS [[51 2.25 14] [51.03 2.375 -3.5]] >>";

fn site() -> GeoMeasure {
    GeoMeasure::of_scene(
        CoordinateSystem::from_text(SystemKind::Geographic, GEOGRAPHIC),
        vec![[51.0, 2.25, 14.0], [51.0, 2.375, 15.0]],
        vec![[0.0, 0.0, 0.0], [-120.5, 4.0, 12.0]],
    )
}

fn site_stated() -> String {
    format!(
        "<< /Type /Measure /Subtype /GEO /GCS << /Type /GEOGCS /WKT ({GEOGRAPHIC}) >>\n\
         /GPTS [51 2.25 14 51 2.375 15] /LPTS [0 0 0 -120.5 4 12] >>"
    )
}

fn measured(measure: impl Into<Measure>, points: Option<PointData>) -> Measured {
    let mut measured = Measured::default();
    measured.measure = Some(measure.into());
    measured.points = points;
    measured
}

#[test]
fn geo_dictionaries_round_trip() {
    let mut viewport = Viewport::new([10.0, 10.0, 110.0, 60.0]).with_measure(every_entry());
    viewport.points = Some(places());

    // A file that states every key of every table reads as what it says.
    let doc = Document::open(atlas(
        "2.0",
        &every_entry_stated(),
        PLACES_STATED,
        &site_stated(),
    ))
    .expect("opens");
    assert_eq!(doc.page(0).expect("a page").viewports(), [viewport.clone()]);
    let holders = [
        (IMAGE, measured(every_entry(), Some(places()))),
        (FORM, measured(every_entry(), Some(places()))),
        (LINE, measured(every_entry(), None)),
        (SCENE, measured(site(), None)),
        (MEDIA, measured(site(), None)),
    ];
    for (holder, stated) in &holders {
        assert_eq!(doc.measured(*holder).as_ref(), Some(stated), "{holder:?}");
    }

    // Written where nothing says a word of it, it is what is read back.
    let doc = blank("2.0");
    let mut editor = doc.editor();
    assert_eq!(set_viewport(&mut editor, 0, 0, &viewport), Ok(()));
    for (holder, stated) in &holders {
        assert_eq!(doc.measured(*holder), Some(Measured::default()));
        assert_eq!(set_measured(&mut editor, *holder, stated), Ok(()));
    }
    for mode in MODES {
        let read = saved(&editor, mode);
        let page = read.page(0).expect("a page");
        assert_eq!(page.viewports(), [viewport.clone()], "{mode:?}");
        for (holder, stated) in &holders {
            assert_eq!(read.measured(*holder).as_ref(), Some(stated), "{mode:?}");
        }

        // With every key of the tables in the file, and no other.
        let page = read.editor().page_ref(0).expect("a page");
        for (object, path) in [
            (page, &["VP", "[0]", "Measure"][..]),
            (IMAGE, &["Measure"]),
            (FORM, &["Measure"]),
            (LINE, &["Measure"]),
        ] {
            assert_eq!(
                keys(&read, object, path),
                "Type Subtype Bounds GCS DCS PDU GPTS LPTS PCSM"
            );
        }
        assert_eq!(keys(&read, IMAGE, &["Measure", "GCS"]), "Type EPSG WKT");
        assert_eq!(keys(&read, IMAGE, &["Measure", "DCS"]), "Type WKT");
        for (object, path) in [
            (page, &["VP", "[0]", "PtData"][..]),
            (IMAGE, &["PtData"]),
            (FORM, &["PtData"]),
        ] {
            assert_eq!(keys(&read, object, path), "Type Subtype Names XPTS");
        }
        for scene in [SCENE, MEDIA] {
            assert_eq!(keys(&read, scene, &["GEO"]), "Type Subtype GCS GPTS LPTS");
        }
    }

    // And taken out, nothing of it is left.
    let read = saved(&editor, WriteMode::Rewrite);
    let mut editor = read.editor();
    for (holder, _) in &holders {
        assert_eq!(
            set_measured(&mut editor, *holder, &Measured::default()),
            Ok(())
        );
    }
    let read = saved(&editor, WriteMode::Incremental);
    for (holder, _) in &holders {
        assert_eq!(read.measured(*holder), Some(Measured::default()));
        let keys = keys(&read, *holder, &[]);
        assert!(!keys.contains("Measure") && !keys.contains("GEO") && !keys.contains("PtData"));
    }
}

/// The dictionaries came to PDF 1.7 with a developer extension (7.12), which
/// a document of that version declares.
#[test]
fn a_map_in_a_1_7_document_declares_its_extension() {
    let level_3 = [DeveloperExtension::new("ADBE", (1, 7), 3)];
    let mut map = every_entry();
    map.matrix = None;
    let boxed = Viewport::new([0.0, 0.0, 9.0, 9.0]);
    let drawing = RectilinearMeasure::new(
        "1:1",
        vec![NumberFormat::new("m", 1.0)],
        vec![NumberFormat::new("m", 1.0)],
        vec![NumberFormat::new("m2", 1.0)],
    );

    for (version, declared) in [("1.7", &level_3[..]), ("2.0", &[]), ("1.6", &[])] {
        // On a page, on an image and as a list of places alone.
        let mut editor = blank(version).editor();
        let viewport = boxed.clone().with_measure(map.clone());
        assert_eq!(add_viewport(&mut editor, 0, &viewport), Ok(1));
        let on_a_page = saved(&editor, WriteMode::Rewrite);
        assert_eq!(on_a_page.extensions(), declared, "{version}");

        for stated in [measured(map.clone(), None), {
            let mut points = Measured::default();
            points.points = Some(places());
            points
        }] {
            let mut editor = blank(version).editor();
            assert_eq!(set_measured(&mut editor, IMAGE, &stated), Ok(()));
            let on_an_image = saved(&editor, WriteMode::Rewrite);
            assert_eq!(on_an_image.extensions(), declared, "{version}");
            assert_eq!(on_an_image.measured(IMAGE), Some(stated));
        }

        // A scale drawing needs none.
        let mut editor = blank(version).editor();
        let viewport = boxed.clone().with_measure(drawing.clone());
        assert_eq!(add_viewport(&mut editor, 0, &viewport), Ok(1));
        assert_eq!(saved(&editor, WriteMode::Rewrite).extensions(), []);
    }

    // And what is written into a document of that version is held to it.
    let mut builder = tinker_pdf::DocumentBuilder::with_version(1, 7);
    builder.add_page(200.0, 100.0, |_| {});
    let doc = authored("an empty page", builder.finish());
    let mut editor = doc.editor();
    let viewports = [boxed.with_measure(map)];
    assert_eq!(add_viewport(&mut editor, 0, &viewports[0]), Ok(0));
    for mode in MODES {
        let bytes = editor.save(&WriteOptions {
            mode,
            ..WriteOptions::default()
        });
        let read = authored(&format!("a map, {mode:?}"), &bytes);
        assert_eq!(read.page(0).expect("a page").viewports(), viewports);
    }
}

#[test]
fn a_map_reads_as_its_file_states_it() {
    let read = |measure: &str, points: &str| {
        let doc = Document::open(atlas("1.7", measure, points, "null")).expect("opens");
        let read = doc.measured(IMAGE).expect("an image");
        assert!(!read.incomplete);
        (
            read.measure
                .and_then(|measure| measure.geospatial().cloned()),
            read.points,
        )
    };
    let map = |entries: &str| {
        let measure = format!("<< /Subtype /GEO {entries} >>");
        read(&measure, "null").0.expect("a map")
    };

    // Nothing stated is nothing said.
    let empty = map("");
    assert_eq!((&empty.system, &empty.display_system), (&None, &None));
    assert_eq!((empty.display_units, empty.matrix), (None, None));
    assert_eq!(empty.bounds, [[0.0; 2]; 0]);
    let none = Registration::Flat {
        places: Vec::new(),
        positions: Vec::new(),
    };
    assert_eq!(empty.registration, none);

    // A list of something else than pairs of numbers is no list of points.
    for list in ["7", "[1 2 3]", "[1 2 /Three 4]", "[[1 2] [3 4]]"] {
        let map = map(&format!("/Bounds {list} /GPTS {list} /LPTS {list}"));
        assert_eq!(map.bounds, empty.bounds, "{list}");
        assert_eq!(map.registration, none, "{list}");
    }
    // Lists of their own lengths are handed back as they are.
    assert_eq!(
        map("/GPTS [51 2 52 3] /LPTS [0 0]").registration,
        Registration::Flat {
            places: vec![[51.0, 2.0], [52.0, 3.0]],
            positions: vec![[0.0, 0.0]],
        }
    );
    // Eleven numbers are no matrix, and units are three, a length, an area
    // and an angle in that order.
    assert_eq!(map("/PCSM [1 0 0 0 1 0 0 0 1 0 0]").matrix, None);
    for units in ["/M", "[/M /SQM]", "[/M /SQM /DEG /M]", "[/SQM /M /DEG]"] {
        assert_eq!(map(&format!("/PDU {units}")).display_units, None, "{units}");
    }
    assert_eq!(
        map("/PDU [/NM /HA /DEG]").display_units,
        Some(DisplayUnits::new(
            LinearUnit::NauticalMile,
            AreaUnit::Hectare,
            AngularUnit::Degree
        ))
    );

    // A system says which kind it is by its type, or by what its text begins
    // with, and is none where neither does.
    let system = |stated: &str| map(&format!("/GCS {stated}")).system;
    assert_eq!(
        system("<< /Type /GEOGCS /EPSG 4326 >>"),
        Some(CoordinateSystem::from_code(SystemKind::Geographic, 4326))
    );
    assert_eq!(
        system("<< /WKT ( ProjCRS[\"x\"]) >>"),
        Some(CoordinateSystem::from_text(
            SystemKind::Projected,
            " ProjCRS[\"x\"]"
        ))
    );
    assert_eq!(system("<< /EPSG 4326 >>"), None);
    assert_eq!(system("<< /WKT (VERT_CS[\"x\"]) >>"), None);
    assert_eq!(
        system("<< /Type /GEOGCS /EPSG -1 /WKT (GEOGCS[\"Lim\\351n\"]) >>"),
        Some(CoordinateSystem::from_text(
            SystemKind::Geographic,
            "GEOGCS[\"Limén\"]"
        ))
    );

    // A list of places has a number for each of its names.
    let points = |stated: &str| read("null", stated).1;
    let listed = points("<< /Names [/LON /LAT /HDOP] /XPTS [[2 51 1.5]] >>").expect("a list");
    assert_eq!(
        listed.axes,
        [
            PointAxis::Longitude,
            PointAxis::Latitude,
            PointAxis::Other("HDOP".to_owned())
        ]
    );
    assert_eq!(listed.points, [[2.0, 51.0, 1.5]]);
    for rows in ["[[2 51] [2 51 1.5]]", "[[2 51 /None]]", "[2 51 1.5]"] {
        let listed = points(&format!("<< /Names [/LON /LAT /ALT] /XPTS {rows} >>"));
        assert_eq!(listed.expect("a list").points, [[0.0; 0]; 0], "{rows}");
    }
    assert_eq!(
        points("<< /Subtype /Mesh /Names [/LAT] /XPTS [[1]] >>"),
        None
    );

    // A scene's measure is a map whether it says so or not, and no other.
    let scene = |stated: &str| {
        let doc = Document::open(atlas("2.0", "null", "null", stated)).expect("opens");
        doc.measured(SCENE).expect("an annotation").measure
    };
    let unnamed = scene("<< /GPTS [51 2 9] /LPTS [0 0 0] >>").expect("a map");
    assert_eq!(
        unnamed.geospatial().expect("a map").registration,
        Registration::Scene {
            places: vec![[51.0, 2.0, 9.0]],
            positions: vec![[0.0, 0.0, 0.0]],
        }
    );
    assert_eq!(scene("<< /Subtype /RL /R (1:1) >>"), None);
}

/// The lists a map holds are paid for from the listing's one budget, however
/// often the page names them.
#[test]
fn a_listing_of_maps_spends_one_budget_and_says_what_it_cut() {
    let (entries, pairs) = (2_048, 8_192);
    let numbers = "7 ".repeat(2 * pairs);
    let file = String::from_utf8(atlas(
        "1.7",
        &format!("<< /Subtype /GEO /GPTS [{numbers}] /LPTS [{numbers}] >>"),
        "null",
        "null",
    ))
    .expect("text")
    .replace(
        "/VP [ <<",
        &format!(
            "/VP [ {} <<",
            "<< /BBox [0 0 9 9] /Measure 10 0 R >> ".repeat(entries)
        ),
    );
    assert!(file.len() < 200_000, "a file of {} bytes", file.len());
    let doc = Document::open(file.into_bytes()).expect("opens");
    let viewports = doc.page(0).expect("a page").viewports();
    assert_eq!(viewports.len(), entries + 1, "every viewport is listed");
    let held: usize = viewports
        .iter()
        .filter_map(|viewport| viewport.measure.as_ref().and_then(Measure::geospatial))
        .map(|map| match &map.registration {
            Registration::Flat { places, positions } => 16 * (places.len() + positions.len()),
            _ => panic!("a scene's"),
        })
        .sum();
    assert!(held <= MAX_MEASURE_BYTES, "{held} bytes held");
    let complete = viewports.iter().take_while(|v| !v.incomplete).count();
    let whole = std::mem::size_of::<GeoMeasure>() + 32 * pairs;
    assert_eq!(complete, MAX_MEASURE_BYTES / whole);
    assert!(viewports[complete..].iter().all(|v| v.incomplete));
}

#[test]
fn changing_a_map_leaves_every_other_entry_as_it_stands() {
    let doc = Document::open(atlas(
        "1.7",
        "<< /Subtype /GEO /GCS 12 0 R /GPTS [51.0000001234 2 52 3] /LPTS [0 0 1 1 7]\n\
         /PDU [/M] /TINK_Note (kept) >>",
        PLACES_STATED,
        &format!("<< /Type /GEOGCS /WKT ({GEOGRAPHIC}) /TINK_Note (kept) >>"),
    ))
    .expect("opens");
    let mut stated = doc.measured(IMAGE).expect("an image");

    // Set to what it is, nothing is written.
    let mut editor = doc.editor();
    assert_eq!(set_measured(&mut editor, IMAGE, &stated), Ok(()));
    assert!(!editor.is_dirty());

    // A boundary given: the system stays the object it was, and the lists
    // are not judged for what the file has wrong in them.
    let Some(Measure::Geospatial(map)) = &mut stated.measure else {
        panic!("a map");
    };
    map.bounds = vec![[0.0, 0.0], [0.5, 1.0], [1.0, 0.0]];
    assert_eq!(set_measured(&mut editor, IMAGE, &stated), Ok(()));
    let read = saved(&editor, WriteMode::Rewrite);
    assert_eq!(read.measured(IMAGE), Some(stated.clone()));
    assert_eq!(
        keys(&read, IMAGE, &["Measure"]),
        "Subtype GCS GPTS LPTS PDU TINK_Note Bounds"
    );
    let measure = at(&read, IMAGE, &["Measure"]);
    assert_eq!(
        measure.get_ref(read.cos().intern(b"GCS")),
        Some(ObjRef::new(12, 0))
    );
    assert_eq!(
        read.cos().stream_decoded(IMAGE).expect("decodes"),
        b"0",
        "the image draws what it drew"
    );
    // The form that shared the measure has the one the file gave it.
    assert_eq!(read.measured(FORM), doc.measured(FORM));

    // Another system: what stood beside the first one's definition was about
    // the first one.
    let Some(Measure::Geospatial(map)) = &mut stated.measure else {
        panic!("a map");
    };
    map.system = Some(CoordinateSystem::from_code(SystemKind::Projected, 32_631));
    assert_eq!(set_measured(&mut editor, IMAGE, &stated), Ok(()));
    let read = saved(&editor, WriteMode::Rewrite);
    assert_eq!(read.measured(IMAGE), Some(stated.clone()));
    assert_eq!(keys(&read, IMAGE, &["Measure", "GCS"]), "Type EPSG");
    let shared = at(&read, FORM, &["Measure", "GCS"]);
    assert_eq!(shared.len(), 3, "the shared object is the file's");

    // One more place, in the list beside it.
    stated
        .points
        .as_mut()
        .expect("a list")
        .points
        .push(vec![0.0, 0.0, 0.0]);
    assert_eq!(set_measured(&mut editor, IMAGE, &stated), Ok(()));
    let read = saved(&editor, WriteMode::Rewrite);
    assert_eq!(read.measured(IMAGE), Some(stated));
}

#[test]
fn what_no_table_allows_of_a_map_is_refused_and_nothing_is_written() {
    let doc = blank("2.0");
    let mut editor = doc.editor();
    let mut refused = |holder: ObjRef, stated: Measured, key: &'static str, fault: Fault| {
        assert_eq!(
            set_measured(&mut editor, holder, &stated),
            Err(MeasureError::Invalid { key, fault }),
            "/{key}"
        );
        assert!(!editor.is_dirty(), "/{key}");
    };
    let map = |change: &dyn Fn(&mut GeoMeasure)| {
        let mut map = every_entry();
        change(&mut map);
        measured(map, None)
    };
    let flat = |places: Vec<[f64; 2]>, positions: Vec<[f64; 2]>| {
        map(&|map: &mut GeoMeasure| {
            map.registration = Registration::Flat {
                places: places.clone(),
                positions: positions.clone(),
            };
        })
    };
    let one = vec![[51.0, 2.0]];

    refused(IMAGE, map(&|map| map.system = None), "GCS", Fault::Missing);
    refused(
        IMAGE,
        map(&|map| map.system.as_mut().expect("one").text = Some("GEOGCS[\"é\"]".to_owned())),
        "WKT",
        Fault::NotAscii,
    );
    refused(
        IMAGE,
        map(&|map| {
            let system = map.display_system.as_mut().expect("one");
            (system.text, system.epsg) = (None, None);
        }),
        "DCS",
        Fault::Missing,
    );
    refused(IMAGE, flat(vec![], vec![]), "GPTS", Fault::Missing);
    refused(IMAGE, flat(one.clone(), vec![]), "LPTS", Fault::Missing);
    refused(
        IMAGE,
        flat(one.clone(), vec![[0.0; 2]; 2]),
        "LPTS",
        Fault::Mismatched,
    );
    refused(
        IMAGE,
        flat(one.clone(), vec![[0.5, 1.000_1]]),
        "LPTS",
        Fault::OutOfRange,
    );
    refused(
        IMAGE,
        flat(vec![[f64::NAN, 2.0]], vec![[0.0, 0.0]]),
        "GPTS",
        Fault::NotFinite,
    );
    refused(
        IMAGE,
        map(&|map| map.bounds = vec![[-0.5, 0.0]]),
        "Bounds",
        Fault::OutOfRange,
    );
    refused(
        IMAGE,
        map(&|map| map.matrix = Some([f64::INFINITY; 12])),
        "PCSM",
        Fault::NotFinite,
    );

    // Pairs are not a scene's, nor triples a plane's, nor a scale drawing
    // what a scene lies in.
    refused(
        SCENE,
        measured(every_entry(), None),
        "GPTS",
        Fault::Mismatched,
    );
    refused(IMAGE, measured(site(), None), "GPTS", Fault::Mismatched);
    let drawing = RectilinearMeasure::new("1:1", vec![], vec![], vec![]);
    refused(SCENE, measured(drawing, None), "Subtype", Fault::NotAllowed);

    // A list of places: whose, and what of.
    let listed = |axes: Vec<PointAxis>, points: Vec<Vec<f64>>| {
        let mut stated = Measured::default();
        stated.points = Some(PointData::new(axes, points));
        stated
    };
    let latitude = || vec![PointAxis::Latitude];
    for (holder, stated, key, fault) in [
        (
            LINE,
            listed(latitude(), vec![]),
            "PtData",
            Fault::NotAllowed,
        ),
        (
            SCENE,
            listed(latitude(), vec![]),
            "PtData",
            Fault::NotAllowed,
        ),
        (IMAGE, listed(vec![], vec![]), "Names", Fault::Missing),
        (
            IMAGE,
            listed(vec![PointAxis::Other("HDOP".to_owned())], vec![]),
            "Names",
            Fault::NotAllowed,
        ),
        (
            IMAGE,
            listed(latitude(), vec![vec![1.0], vec![1.0, 2.0]]),
            "XPTS",
            Fault::Mismatched,
        ),
        (
            IMAGE,
            listed(latitude(), vec![vec![f64::NAN]]),
            "XPTS",
            Fault::NotFinite,
        ),
    ] {
        refused(holder, stated, key, fault);
    }

    // What only PDF 2.0 has is not written into a document of 1.7.
    let doc = blank("1.7");
    let mut editor = doc.editor();
    let mut points = Viewport::new([10.0, 10.0, 110.0, 60.0]);
    points.points = Some(places());
    for (written, key) in [
        (
            set_measured(&mut editor, IMAGE, &measured(every_entry(), None)),
            "PCSM",
        ),
        (
            set_measured(&mut editor, SCENE, &measured(site(), None)),
            "GEO",
        ),
        (set_viewport(&mut editor, 0, 0, &points), "PtData"),
    ] {
        let fault = Fault::Later;
        assert_eq!(written, Err(MeasureError::Invalid { key, fault }));
    }
    assert!(!editor.is_dirty());
}

/// A map in degrees whose positions are the corners of its box, in the order
/// upper left, lower left, lower right, upper right.
fn corners(places: [[f64; 2]; 4]) -> GeoMeasure {
    GeoMeasure::new(
        CoordinateSystem::from_text(SystemKind::Geographic, GEOGRAPHIC),
        places.to_vec(),
        vec![[0.0, 1.0], [0.0, 0.0], [1.0, 0.0], [1.0, 1.0]],
    )
}

#[track_caller]
fn close(found: [f64; 2], expected: [f64; 2], within: f64) {
    let off = [found[0] - expected[0], found[1] - expected[1]];
    assert!(
        off[0].abs() <= within && off[1].abs() <= within,
        "{found:?}, not {expected:?}"
    );
}

#[test]
fn page_points_map_by_the_affine() {
    // A map a tenth of a turn round its lower left corner: what the unit
    // square's `(u, v)` shows, by the test's own arithmetic.
    let shown = |u: f64, v: f64| {
        [
            51.0 - 0.0125 * u + 0.05 * v,
            2.25 + 0.125 * u + 0.031_25 * v,
        ]
    };
    let mut map = corners([
        shown(0.0, 1.0),
        shown(0.0, 0.0),
        shown(1.0, 0.0),
        shown(1.0, 1.0),
    ]);
    let doc = Document::open(atlas("1.7", "null", "null", "null")).expect("opens");
    let mut editor = doc.editor();
    let viewport = Viewport::new([10.0, 10.0, 110.0, 60.0]).with_measure(map.clone());
    assert_eq!(set_viewport(&mut editor, 0, 0, &viewport), Ok(()));
    let read = saved(&editor, WriteMode::Rewrite);
    let viewport = read.page(0).expect("a page").viewport_at(50.0, 50.0);
    let laid = viewport.expect("a viewport").georeference().expect("a map");
    for (x, y) in [
        (10.0, 10.0),
        (110.0, 60.0),
        (60.0, 35.0),
        (35.0, 57.5),
        (-90.0, 260.0),
    ] {
        let place = shown((x - 10.0) / 100.0, (y - 10.0) / 50.0);
        close(laid.registered_at(x, y), place, 1e-13);
        let point = laid.position_of_registered(place).expect("a point");
        close(point, [x, y], 1e-10);
    }

    // The first corner of the box is where the unit square begins, whichever
    // of the four it is.
    for (bbox, u, v) in [
        ([110.0, 60.0, 10.0, 10.0], 0.75, 0.9),
        ([10.0, 60.0, 110.0, 10.0], 0.25, 0.9),
        ([110.0, 10.0, 10.0, 60.0], 0.75, 0.1),
    ] {
        let laid = Viewport::new(bbox).with_measure(map.clone());
        let laid = laid.georeference().expect("a map");
        close(laid.registered_at(35.0, 15.0), shown(u, v), 1e-13);
    }
    // An image is drawn in the unit square.
    let laid = map.georeference([0.0, 0.0, 1.0, 1.0]).expect("a map");
    close(laid.registered_at(0.375, 0.625), shown(0.375, 0.625), 1e-13);

    // The places of a projected system are its own, eastings and northings.
    let metres = every_entry().georeference([10.0, 10.0, 110.0, 60.0]);
    let metres = metres.expect("a map");
    close(
        metres.registered_at(110.0, 60.0),
        [460_000.0, 5_655_000.0],
        1e-8,
    );
    close(
        metres.registered_at(60.0, 60.0),
        [455_000.0, 5_655_000.25],
        1e-8,
    );

    // Places that agree on no affine are missed by as little as one can: of
    // the four corners of a square, one lifted by four, a plane rises two a
    // side and misses each by one.
    map = corners([[10.0, 0.0], [10.0, 0.0], [10.0, 8.0], [14.0, 8.0]]);
    let laid = map.georeference([0.0, 0.0, 1.0, 1.0]).expect("a map");
    for (point, latitude) in [
        ([0.0, 0.0], 9.0),
        ([1.0, 0.0], 11.0),
        ([0.0, 1.0], 11.0),
        ([1.0, 1.0], 13.0),
    ] {
        let [found, longitude] = laid.registered_at(point[0], point[1]);
        close([found, longitude], [latitude, 8.0 * point[0]], 1e-12);
    }

    // The shorter of two lists that differ says which positions have places.
    map.registration = Registration::Flat {
        places: vec![[1.0, 2.0], [1.0, 3.0], [2.0, 2.0]],
        positions: vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [0.3, 0.9]],
    };
    let laid = map.georeference([0.0, 0.0, 1.0, 1.0]).expect("a map");
    close(laid.registered_at(0.5, 0.5), [1.5, 2.5], 1e-15);
}

#[test]
fn a_map_runs_on_over_the_antimeridian() {
    let laid = |places| {
        let viewport = Viewport::new([0.0, 0.0, 100.0, 100.0]).with_measure(corners(places));
        viewport.georeference().expect("a map")
    };
    // Twenty degrees of the Pacific.
    let pacific = laid([
        [10.0, 170.0],
        [-10.0, 170.0],
        [-10.0, -170.0],
        [10.0, -170.0],
    ]);
    close(pacific.registered_at(50.0, 50.0), [0.0, 180.0], 1e-12);
    close(pacific.registered_at(75.0, 50.0), [0.0, 185.0], 1e-12);
    for longitude in [-175.0, 185.0, 545.0] {
        let point = pacific.position_of_registered([0.0, longitude]);
        close(point.expect("a point"), [75.0, 50.0], 1e-11);
    }
    // The whole world, whose edges are one meridian: each is where it says.
    let world = laid([
        [90.0, -180.0],
        [-90.0, -180.0],
        [-90.0, 180.0],
        [90.0, 180.0],
    ]);
    close(world.registered_at(50.0, 50.0), [0.0, 0.0], 1e-12);
    for (longitude, x) in [(-180.0, 0.0), (180.0, 100.0), (190.0, 100.0 / 36.0)] {
        let point = world.position_of_registered([0.0, longitude]);
        close(point.expect("a point"), [x, 50.0], 1e-11);
    }
    // One that is printed the wrong way round is left as it says it is.
    let mirrored = laid([[10.0, 20.0], [-10.0, 20.0], [-10.0, 10.0], [10.0, 10.0]]);
    close(mirrored.registered_at(25.0, 50.0), [0.0, 17.5], 1e-12);
}

#[test]
fn a_map_that_does_not_say_where_it_lies_is_refused() {
    let unit = [0.0, 0.0, 1.0, 1.0];
    let places = [[10.0, 0.0], [0.0, 0.0], [0.0, 10.0], [10.0, 10.0]];
    let registered = |positions: Vec<[f64; 2]>| {
        let mut map = corners(places);
        map.registration = Registration::Flat {
            places: places.to_vec(),
            positions,
        };
        map.georeference(unit)
    };
    for positions in [
        vec![],
        vec![[0.0, 0.0], [1.0, 1.0]],
        vec![[0.5, 0.5]; 4],
        vec![[0.0, 0.0], [0.1, 0.3], [0.2, 0.6], [0.3, 0.9]],
        vec![[0.0, 0.7], [0.1, 0.7], [0.2, 0.7]],
    ] {
        assert_eq!(registered(positions), Err(GeoError::Unregistered));
    }
    let map = corners(places);
    for bbox in [
        [0.0, 0.0, 0.0, 1.0],
        [0.0, 5.0, 1.0, 5.0],
        [0.0, 0.0, f64::NAN, 1.0],
        [0.0, 0.0, f64::INFINITY, 1.0],
    ] {
        assert_eq!(map.georeference(bbox), Err(GeoError::NoArea));
    }
    assert_eq!(site().georeference(unit), Err(GeoError::Scene));
    let bare = Viewport::new(unit);
    assert_eq!(bare.georeference(), Err(GeoError::NoMap));
    let drawing = RectilinearMeasure::new("1:1", vec![], vec![], vec![]);
    let drawing = bare.with_measure(drawing).georeference();
    assert_eq!(drawing, Err(GeoError::NoMap));

    // Places all on one line are shown somewhere, and what is off it nowhere.
    let line = corners([[1.0, 1.0], [0.0, 0.0], [0.0, 0.0], [1.0, 1.0]]);
    let line = line.georeference(unit).expect("a map");
    close(line.registered_at(0.5, 0.25), [0.25, 0.25], 1e-12);
    assert_eq!(line.position_of_registered([0.25, 0.25]), None);
}

/// Degrees, minutes and seconds as degrees.
fn degrees(degrees: f64, minutes: f64, seconds: f64) -> f64 {
    degrees + minutes / 60.0 + seconds / 3600.0
}

/// A ten-thousandth of a second of arc, which the Ordnance Survey's guide
/// states its angles to and which is three millimetres.
const FINE: f64 = 0.0001 / 3600.0;

/// Great Britain's datum, by the figures of Ordnance Survey, *A Guide to
/// Coordinate Systems in Great Britain*, V3.6: annex A's ellipsoid, its
/// flattening as OGC 01-009's own example has it, and 6.6's seven parameters,
/// which go from WGS 84 and are turned round here, as a definition has them.
const DATUM: &str = r#"GEOGCS["OSGB 1936",DATUM["OSGB_1936",SPHEROID["Airy 1830",6377563.396,299.3249646],TOWGS84[446.448,-125.157,542.060,0.1502,0.2470,0.8421,-20.4894]],PRIMEM["Greenwich",0],UNIT["degree",0.0174532925199433]]"#;

fn grid() -> CoordinateSystem {
    let text = format!(
        "PROJCS[\"National Grid\",{DATUM},PROJECTION[\"Transverse_Mercator\"],\
         PARAMETER[\"latitude_of_origin\",49],PARAMETER[\"central_meridian\",-2],\
         PARAMETER[\"scale_factor\",0.9996012717],PARAMETER[\"false_easting\",400000],\
         PARAMETER[\"false_northing\",-100000],UNIT[\"metre\",1]]"
    );
    CoordinateSystem::from_text(SystemKind::Projected, &text)
}

/// The guide's worked point of annex C, in both of its forms.
const COORDINATES: [f64; 2] = [651_409.903, 313_177.270];

fn worked() -> [f64; 2] {
    [degrees(52.0, 39.0, 27.2531), degrees(1.0, 43.0, 4.5177)]
}

/// A map of a sphere whose parallels lie at the sines of their latitudes, by
/// the places stated, and its sphere's radius.
fn world(places: [[f64; 2]; 4]) -> GeoMeasure {
    let text = "PROJCS[\"world\",GEOGCS[\"sphere\",DATUM[\"sphere\",\
                SPHEROID[\"sphere\",6371000,0]],PRIMEM[\"Greenwich\",0],\
                UNIT[\"degree\",0.0174532925199433]],\
                PROJECTION[\"Cylindrical_Equal_Area\"],PARAMETER[\"standard_parallel_1\",0],\
                PARAMETER[\"central_meridian\",0],UNIT[\"metre\",1]]";
    let mut map = corners(places);
    map.system = Some(CoordinateSystem::from_text(SystemKind::Projected, text));
    map
}

const RADIUS: f64 = 6_371_000.0;

/// `viewport` on the first page of a file, written and read back.
fn printed(version: &str, viewport: &Viewport, mode: WriteMode) -> Viewport {
    let doc = Document::open(atlas(version, "null", "null", "null")).expect("opens");
    let mut editor = doc.editor();
    assert_eq!(set_viewport(&mut editor, 0, 0, viewport), Ok(()));
    let read = saved(&editor, mode);
    let page = read.page(0).expect("a page");
    page.viewport_at(50.0, 50.0).expect("a viewport")
}

#[test]
fn page_points_give_latitude_and_longitude() {
    // A square kilometre and a half of Norfolk, by its corners' eastings and
    // northings, and where the guide's point is on it: by the test's own
    // arithmetic.
    let norfolk = GeoMeasure::new(
        grid(),
        vec![
            [651_000.0, 313_000.0],
            [652_000.0, 313_000.0],
            [652_000.0, 313_500.0],
            [651_000.0, 313_500.0],
        ],
        vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
    );
    let viewport = Viewport::new([10.0, 10.0, 110.0, 60.0]).with_measure(norfolk.clone());
    let point = [10.0 + 0.409_903 * 100.0, 10.0 + 0.354_54 * 50.0];
    for mode in MODES {
        let laid = printed("2.0", &viewport, mode).georeference();
        let laid = laid.expect("a map");
        let [x, y] = point;
        close(laid.projected_at(x, y).unwrap(), COORDINATES, 1e-6);
        close(laid.registered_at(x, y), COORDINATES, 1e-6);
        close(laid.place_at(x, y).unwrap(), worked(), FINE);
        close(
            laid.position_of_projected(COORDINATES).unwrap(),
            point,
            1e-7,
        );
        // A millimetre here is a ten-thousandth of a point.
        close(laid.position_of(worked()).unwrap(), point, 5e-4);
        let there = laid.wgs84_at(x, y).unwrap();
        close(laid.position_of_wgs84(there).unwrap(), point, 1e-6);
    }

    // By the matrix, an image's, a quarter of a turn round: it stands before
    // the places stated.
    let mut turned = norfolk.clone();
    turned.matrix = Some([
        0.0, -1000.0, 0.0, 1000.0, 0.0, 0.0, 0.0, 0.0, 1.0, 651_000.0, 314_000.0, 0.0,
    ]);
    let laid = turned.georeference([0.0, 0.0, 1.0, 1.0]).expect("a map");
    let point = [0.822_73, 0.409_903];
    close(
        laid.projected_at(point[0], point[1]).unwrap(),
        COORDINATES,
        1e-6,
    );
    close(laid.place_at(point[0], point[1]).unwrap(), worked(), FINE);
    close(laid.position_of(worked()).unwrap(), point, 5e-6);
    close(laid.registered_at(1.0, 1.0), [652_000.0, 313_500.0], 1e-6);
    // Where the places say nothing, it says where the map lies.
    turned.registration = Registration::Flat {
        places: vec![[52.6, 1.7]],
        positions: vec![[0.0, 0.0]],
    };
    let laid = turned.georeference([0.0, 0.0, 1.0, 1.0]).expect("a map");
    close(laid.registered_at(point[0], point[1]), COORDINATES, 1e-6);
    // One that flattens the map says nothing.
    turned.matrix = Some([0.0; 12]);
    let flat = turned.georeference([0.0, 0.0, 1.0, 1.0]);
    assert_eq!(flat, Err(GeoError::Unregistered));

    // The world in degrees, as the dictionaries' first form has a projected
    // system's places: half of the way from the equator to the pole, on this
    // map, is the parallel whose sine is a half.
    let globe = world([
        [90.0, -180.0],
        [-90.0, -180.0],
        [-90.0, 180.0],
        [90.0, 180.0],
    ]);
    let viewport = Viewport::new([0.0, 0.0, 200.0, 100.0]).with_measure(globe);
    let laid = printed("1.7", &viewport, WriteMode::Rewrite).georeference();
    let laid = laid.expect("a map");
    for (point, place, up) in [
        ([150.0, 75.0], [30.0, 90.0], 0.5),
        ([50.0, 25.0], [-30.0, -90.0], -0.5),
        ([100.0, 50.0], [0.0, 0.0], 0.0),
    ] {
        let [x, y] = point;
        close(laid.place_at(x, y).unwrap(), place, 1e-12);
        close(laid.position_of(place).unwrap(), point, 1e-12);
        let along = RADIUS * place[1].to_radians();
        close(laid.projected_at(x, y).unwrap(), [along, RADIUS * up], 1e-8);
    }
    // Run evenly between its places, the same point is another parallel's.
    close(laid.registered_at(150.0, 75.0), [45.0, 90.0], 1e-12);
    // Above the pole there is nothing.
    assert_eq!(laid.place_at(100.0, 101.0), Err(GeoError::OffTheMap));
    for place in [[90.5, 0.0], [f64::NAN, 0.0], [0.0, f64::INFINITY]] {
        assert_eq!(laid.position_of(place), Err(GeoError::OffTheMap));
        assert_eq!(laid.position_of_wgs84(place), Err(GeoError::OffTheMap));
    }
}

#[test]
fn a_geographic_maps_places_go_to_wgs_84_and_back() {
    // Annex D's point, on Great Britain's datum and on the satellites'.
    let there = [degrees(53.0, 36.0, 42.2972), -degrees(1.0, 39.0, 46.5416)];
    let satellites = [degrees(53.0, 36.0, 43.1653), -degrees(1.0, 39.0, 51.9920)];
    let mut map = corners([[53.7, -1.7], [53.6, -1.7], [53.6, -1.6], [53.7, -1.6]]);
    map.system = Some(CoordinateSystem::from_text(SystemKind::Geographic, DATUM));
    let laid = map.georeference([0.0, 0.0, 1.0, 1.0]).expect("a map");
    let [x, y] = [(there[1] + 1.7) / 0.1, (there[0] - 53.6) / 0.1];
    close(laid.place_at(x, y).unwrap(), there, 1e-13);
    // Seven parameters turned round undo themselves to about a centimetre, and
    // the guide's point is three hundred metres up where a map's is not, which
    // two ellipsoids' uprights make five millimetres of. The change is of a
    // hundred metres.
    close(laid.wgs84_at(x, y).unwrap(), satellites, 5.0 * FINE);
    // The box is a tenth of a degree across.
    let point = laid.position_of_wgs84(satellites).unwrap();
    close(point, [x, y], 5.0 * FINE / 0.1);
    let round = laid.position_of_wgs84(laid.wgs84_at(x, y).unwrap());
    close(round.unwrap(), [x, y], 1e-10);
    // Its numbers are its place, and it has no others.
    assert_eq!(laid.projected_at(x, y), Err(GeoError::Geographic));
    assert_eq!(
        laid.position_of_projected([0.0, 0.0]),
        Err(GeoError::Geographic)
    );
    // The matrix means nothing under it.
    map.matrix = Some([1.0; 12]);
    let by_places = map.georeference([0.0, 0.0, 1.0, 1.0]).expect("a map");
    assert_eq!(by_places, laid);

    // Longitudes from Paris are Paris's until they are the world's.
    let text = "GEOGCS[\"p\",DATUM[\"d\",SPHEROID[\"WGS 84\",6378137,298.257223563],\
                TOWGS84[0,0,0]],PRIMEM[\"Paris\",2.33722917],\
                UNIT[\"degree\",0.0174532925199433]]";
    map.system = Some(CoordinateSystem::from_text(SystemKind::Geographic, text));
    let laid = map.georeference([0.0, 0.0, 1.0, 1.0]).expect("a map");
    close(laid.place_at(0.5, 0.5).unwrap(), [53.65, -1.65], 1e-12);
    let there = [53.65, -1.65 + 2.337_229_17];
    close(laid.wgs84_at(0.5, 0.5).unwrap(), there, 1e-12);

    // Over the antimeridian the places come back within half a turn, and past
    // a pole there are none.
    let pacific = corners([[90.0, 170.0], [70.0, 170.0], [70.0, -170.0], [90.0, -170.0]]);
    let laid = pacific.georeference([0.0, 0.0, 1.0, 1.0]).expect("a map");
    close(laid.place_at(0.75, 0.5).unwrap(), [80.0, -175.0], 1e-12);
    close(laid.wgs84_at(0.75, 0.5).unwrap(), [80.0, -175.0], 1e-12);
    for longitude in [-175.0, 185.0] {
        let point = laid.position_of([80.0, longitude]).unwrap();
        close(point, [0.75, 0.5], 1e-12);
    }
    close(laid.place_at(0.25, 1.0).unwrap(), [90.0, 175.0], 1e-12);
    assert_eq!(laid.place_at(0.25, 1.01), Err(GeoError::OffTheMap));
}

#[test]
fn a_system_that_is_not_understood_says_so_and_answers_the_rest() {
    let unit = [0.0, 0.0, 1.0, 1.0];
    let metres = |system: Option<CoordinateSystem>| {
        let mut map = corners([
            [651_000.0, 313_500.0],
            [651_000.0, 313_000.0],
            [652_000.0, 313_000.0],
            [652_000.0, 313_500.0],
        ]);
        map.system = system;
        map.georeference(unit).expect("a map")
    };
    let unknown = PROJECTED.replace("Transverse_Mercator", "Krovak");
    let of = |kind, text: &str| Some(CoordinateSystem::from_text(kind, text));
    let words = |words: &str| GeoError::Definition(words.to_owned());
    let other = words("the definition is not of the kind its dictionary says");
    for (system, why) in [
        (None, GeoError::NoSystem),
        (
            Some(CoordinateSystem::from_code(SystemKind::Projected, 27_700)),
            GeoError::Code(27_700),
        ),
        (
            of(SystemKind::Projected, &unknown),
            words("the projection Krovak is not supported"),
        ),
        (
            of(SystemKind::Projected, "PROJCS[\"a\""),
            words("the text is not a definition from byte 10 on"),
        ),
        (of(SystemKind::Projected, GEOGRAPHIC), other.clone()),
    ] {
        // The eastings and northings are the file's own.
        let laid = metres(system);
        let middle = [651_500.0, 313_250.0];
        close(laid.projected_at(0.5, 0.5).unwrap(), middle, 1e-8);
        close(
            laid.position_of_projected(middle).unwrap(),
            [0.5, 0.5],
            1e-12,
        );
        assert_eq!(laid.place_at(0.5, 0.5), Err(why.clone()));
        assert_eq!(laid.wgs84_at(0.5, 0.5), Err(why.clone()));
        assert_eq!(laid.position_of([52.0, 1.0]), Err(why.clone()));
        assert_eq!(laid.position_of_wgs84([52.0, 1.0]), Err(why));
    }

    // Degrees cannot be taken to eastings without it, and are a geographic
    // map's places all the same.
    let places = [[10.0, 0.0], [0.0, 0.0], [0.0, 10.0], [10.0, 10.0]];
    let mut map = corners(places);
    map.system = of(SystemKind::Projected, &unknown);
    let laid = map.georeference(unit).expect("a map");
    let why = words("the projection Krovak is not supported");
    assert_eq!(laid.projected_at(0.5, 0.5), Err(why.clone()));
    assert_eq!(laid.place_at(0.5, 0.5), Err(why));
    close(laid.registered_at(0.5, 0.5), [5.0, 5.0], 1e-12);
    for (system, why) in [
        (
            CoordinateSystem::from_code(SystemKind::Geographic, 4326),
            GeoError::Code(4326),
        ),
        (
            CoordinateSystem::from_text(SystemKind::Geographic, PROJECTED),
            other,
        ),
        (
            CoordinateSystem::from_text(
                SystemKind::Geographic,
                &GEOGRAPHIC.replace("WGS_1984", "Somewhere"),
            ),
            GeoError::NoTransformation,
        ),
    ] {
        map.system = Some(system);
        let laid = map.georeference(unit).expect("a map");
        close(laid.place_at(0.5, 0.5).unwrap(), [5.0, 5.0], 1e-12);
        assert_eq!(laid.wgs84_at(0.5, 0.5), Err(why.clone()));
        assert_eq!(laid.position_of_wgs84([5.0, 5.0]), Err(why));
    }

    // Places the map's own projection does not hold leave it nowhere.
    let mut poles = world(places);
    poles.system = of(
        SystemKind::Projected,
        &PROJECTED.replace("Transverse_Mercator", "Mercator"),
    );
    assert!(poles.georeference(unit).is_ok());
    poles.registration = Registration::Flat {
        places: vec![[90.0, 0.0], [0.0, 0.0], [0.0, 10.0]],
        positions: vec![[0.0, 1.0], [0.0, 0.0], [1.0, 0.0]],
    };
    let laid = poles.georeference(unit).expect("a map");
    assert_eq!(laid.projected_at(0.5, 0.5), Err(GeoError::Unregistered));
    assert_eq!(laid.place_at(0.5, 0.5), Err(GeoError::Unregistered));
}
