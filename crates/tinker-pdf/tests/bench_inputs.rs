//! The benchmark set's inputs reach every build a paired run times as the
//! bytes the first process to need them wrote, and its harness reads the
//! lists `baseline.json` commits.
//!
//! A paired run sets `TINKER_BENCH_FIXTURES` to one directory for every
//! process of all three builds (`docs/design/performance.md`, MS-02, "The
//! inputs both sides are timed on"), and `benches/support/inputs.rs` reads
//! each input from the file of its name there, writing it first when the
//! directory holds none. The tests reach that file by path, as the peak and
//! level-6 tests do, and hand its store a directory of their own, so no test
//! sets the variable the whole process shares. They reach the harness's list
//! reader, `benches/support/list.rs`, the same way.

mod annotation_support;
mod written_support;

use std::cell::Cell;
use std::path::{Path, PathBuf};

/// The benchmark set's generators and the store they are read through.
#[allow(
    dead_code,
    reason = "the store is held here, and a few of the generators feed it"
)]
#[path = "../benches/support/inputs.rs"]
mod inputs;

/// The reader of `baseline.json`'s lists the harness hands criterion.
#[allow(dead_code, reason = "its reader is held here, the committed file read")]
#[path = "../benches/support/list.rs"]
mod list;

/// The page of colour glyphs the write and render groups time.
#[path = "../benches/support/colour.rs"]
mod colour;

use inputs::{Fixture, Store};
use tinker_pdf::RenderOptions;

/// An empty directory of this test's own.
fn empty(test: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("bench-inputs")
        .join(test);
    if dir.exists() {
        std::fs::remove_dir_all(&dir).expect("the test's old directory goes");
    }
    std::fs::create_dir_all(&dir).expect("the test's directory");
    dir
}

/// The names `dir` holds, sorted.
fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .expect("the directory reads")
        .map(|entry| {
            entry
                .expect("an entry")
                .file_name()
                .into_string()
                .expect("a UTF-8 name")
        })
        .collect();
    names.sort();
    names
}

#[test]
fn an_input_is_written_into_the_directory_once_and_read_back_by_every_later_call() {
    let dir = empty("written-once");
    let store = Store::shared(&dir);
    let generated = Cell::new(0);
    let generate = || {
        generated.set(generated.get() + 1);
        inputs::three_pages()
    };

    let first = store.bytes("three-pages.pdf", generate);
    written_support::authored("the three-page input", &first);
    assert_eq!(generated.get(), 1, "the first call generates the input");
    assert_eq!(
        first,
        inputs::three_pages(),
        "and is handed what it generated"
    );
    assert_eq!(
        std::fs::read(dir.join("three-pages.pdf")).expect("the input was written"),
        first,
        "the directory holds the bytes the first call generated"
    );

    for _ in 0..3 {
        let again = Store::shared(&dir).bytes("three-pages.pdf", || {
            panic!("an input the directory holds is never generated again")
        });
        assert_eq!(
            again, first,
            "a later call reads the first call's bytes back"
        );
    }

    // What a later call hands back is the file, whoever wrote it: a base or
    // the planning baseline reads what the head's process wrote.
    std::fs::write(dir.join("three-pages.pdf"), b"the head's bytes").expect("rewritten");
    assert_eq!(
        store.bytes("three-pages.pdf", || panic!("never generated again")),
        b"the head's bytes",
        "a later call reads the file the directory holds now"
    );
    assert_eq!(generated.get(), 1, "the input was generated once in all");
    assert_eq!(
        names(&dir),
        ["three-pages.pdf"],
        "the input alone was written, whole, under its own name"
    );
}

#[test]
fn a_file_a_child_reads_is_the_one_the_first_call_wrote() {
    let dir = empty("child-file");
    let store = Store::shared(&dir);
    let path = store.file("small-3.pdf", || inputs::small(3));
    assert_eq!(path, dir.join("small-3.pdf"), "the file is the directory's");
    assert_eq!(
        std::fs::read(&path).expect("it was written"),
        inputs::small(3)
    );
    let again = store.file("small-3.pdf", || {
        panic!("a file there is never written again")
    });
    assert_eq!(again, path, "a later call hands back the same file");

    // A file the in-process store wrote is the one a child reads, and the
    // other way round, so an operation and its CLI twin time one input.
    let read = store.bytes("small-3.pdf", || panic!("the file is there"));
    written_support::authored("the three small pages", &read);
    assert_eq!(read, inputs::small(3));
    let bytes = store.bytes("dense-1.pdf", || inputs::dense(1, 0));
    written_support::authored("the dense page", &bytes);
    let file = store.file("dense-1.pdf", || panic!("the bytes were written"));
    assert_eq!(std::fs::read(file).expect("it reads"), bytes);
    assert_eq!(names(&dir), ["dense-1.pdf", "small-3.pdf"]);
}

#[test]
fn a_set_a_scan_text_and_a_bitmap_come_back_as_they_went_in() {
    let dir = empty("shapes");
    let store = Store::shared(&dir);

    let set = || {
        vec![
            Fixture {
                name: "b.svg".to_string(),
                bytes: b"<svg/>".to_vec().into(),
            },
            Fixture {
                name: "a.svg".to_string(),
                bytes: Vec::new().into(),
            },
        ]
    };
    for _ in 0..2 {
        let read = store.set("svg.bundle", set);
        let read: Vec<(&str, &[u8])> = read
            .iter()
            .map(|fixture| (fixture.name.as_str(), &fixture.bytes[..]))
            .collect();
        assert_eq!(
            read,
            [("b.svg", &b"<svg/>"[..]), ("a.svg", &b""[..])],
            "the set's files, by name and in its order"
        );
    }

    let bits: Vec<u8> = (0u8..6).collect();
    for _ in 0..2 {
        let (width, height, read) = store.scan("scan.bits", || (10, 3, bits.clone().into()));
        assert_eq!((width, height, &read[..]), (10, 3, &bits[..]));
    }

    for _ in 0..2 {
        assert_eq!(
            store.text("words.txt", || "crème brûlée".to_string()),
            "crème brûlée"
        );
    }

    let render = || {
        written_support::authored("the near-blank page", inputs::near_blank())
            .page(0)
            .expect("a page")
            .render(&RenderOptions::at_dpi(36.0))
    };
    let drawn = render();
    for _ in 0..2 {
        let read = store.bitmap("near-blank.pixels", render);
        assert_eq!(
            (
                read.width,
                read.height,
                read.format,
                read.stride,
                read.premultiplied
            ),
            (
                drawn.width,
                drawn.height,
                drawn.format,
                drawn.stride,
                drawn.premultiplied
            ),
            "the bitmap's shape"
        );
        assert!(read.data == drawn.data, "the bitmap's pixels");
        assert!(
            read.warnings.is_empty(),
            "a stored bitmap carries no warnings"
        );
        assert_eq!(
            read.to_png(),
            drawn.to_png(),
            "and encodes as the render does"
        );
    }
    assert_eq!(
        names(&dir),
        ["near-blank.pixels", "scan.bits", "svg.bundle", "words.txt"]
    );
}

#[test]
fn a_bundle_holds_its_parts_and_nothing_else() {
    let bundle = inputs::bundle(&[("width", &7u32.to_le_bytes()), ("", b"")]);
    assert_eq!(
        inputs::unbundle(&bundle, "two parts"),
        [
            ("width".to_string(), 7u32.to_le_bytes().to_vec()),
            (String::new(), Vec::new())
        ]
    );
    assert!(inputs::unbundle(&inputs::bundle(&[]), "none").is_empty());
}

#[test]
#[should_panic(expected = "is no bundle")]
fn a_file_that_is_no_bundle_is_refused() {
    inputs::unbundle(b"%PDF-1.7", "a PDF");
}

#[test]
#[should_panic(expected = "ends inside a part")]
fn a_bundle_cut_short_is_refused() {
    let bundle = inputs::bundle(&[("bits", &[1, 2, 3])]);
    inputs::unbundle(&bundle[..bundle.len() - 1], "a short bundle");
}

#[test]
#[should_panic(expected = "ends inside a length")]
fn a_bundle_cut_inside_a_length_is_refused() {
    let bundle = inputs::bundle(&[("bits", &[1, 2, 3])]);
    inputs::unbundle(&bundle[..bundle.len() - 9], "a short bundle");
}

#[test]
#[should_panic(expected = "holds every row of its bits")]
fn a_scan_short_of_its_rows_is_refused() {
    let dir = empty("short-scan");
    Store::shared(&dir).scan("scan.bits", || (10, 3, vec![0; 5].into()));
}

#[test]
#[should_panic(expected = "the parts of the bundle")]
fn a_bitmap_of_other_parts_is_refused() {
    let dir = empty("other-bitmap");
    std::fs::write(
        dir.join("page.pixels"),
        inputs::bundle(&[("width", &1u32.to_le_bytes())]),
    )
    .expect("written");
    Store::shared(&dir).bitmap("page.pixels", || panic!("the file is there"));
}

/// A list file with every shape of value the reader passes over.
const LISTS: &str = r#"{
  "note": ["a \"quoted\" line\twith escapes é 😀", "x"],
  "calibration": { "operation": "calibration/text of 5 dense pages",
                   "planning_ms": 37.6 },
  "groups": [
    { "group": "open", "operations": [
        { "name": "open the AES-256 file", "unit": "none",
          "per_iteration": 6, "calls": 6, "feature": "one-of-its-own",
          "gate": { "floor": 1 } },
        { "name": "open a 3-page document", "unit": "bytes",
          "per_iteration": 10985, "calls": 1,
          "gate": { "held": true, "relations": [ { "to": "x", "at_most": 3.6e0 } ] },
          "paired": null }
    ] },
    { "group": "text", "operations": [] }
  ],
  "machines": [ { "machine": "m", "id": "open/x", "nanos": -1.5E+3 } ]
}"#;

#[test]
fn a_list_is_read_by_its_group_whatever_surrounds_it() {
    assert_eq!(
        list::list(LISTS, "open"),
        Ok(vec![
            list::Listed {
                name: "open the AES-256 file".to_string(),
                unit: "none".to_string(),
                per_iteration: 6,
                feature: Some("one-of-its-own".to_string()),
            },
            list::Listed {
                name: "open a 3-page document".to_string(),
                unit: "bytes".to_string(),
                per_iteration: 10985,
                feature: None,
            },
        ])
    );
    assert_eq!(list::list(LISTS, "text"), Ok(Vec::new()));
}

#[test]
fn a_list_the_reader_cannot_read_is_refused_by_what_is_wrong() {
    let refused =
        |text: &str, group: &str| list::list(text, group).expect_err("the reader refuses it");
    assert!(refused(LISTS, "render").contains("no `render` list"));
    assert!(refused("{}", "open").contains("no `groups` list"));
    assert!(refused(&format!("{LISTS} x"), "open").contains("goes on past its value"));
    assert!(refused(&LISTS.replace("10985", "10985.5"), "open").contains("no count"));
    assert!(refused(&LISTS.replace("\"unit\": \"bytes\",", ""), "open").contains("no `unit`"));
    assert!(refused(&LISTS.replace("\"x\"]", "\"x\""), "open").contains("in an array"));
    assert!(
        refused(&LISTS.replace("\"one-of-its-own\"", "true"), "open")
            .contains("a `feature` that is no string")
    );
    assert!(refused(&LISTS[..LISTS.len() / 2], "open").contains("at byte"));
}

/// What a wasm build of the harness leaves out is read from the committed
/// `wasm.json` by the harness's own reader, and every id it reads is an
/// operation of a committed list, so a leg leaves out what the file names
/// and nothing a slip in it would hide.
#[test]
fn the_wasm_exclusions_read_as_operations_of_the_lists() {
    let excluded = list::excluded_on_wasm();
    assert!(!excluded.is_empty(), "the committed exclusions");
    for id in &excluded {
        let (group, name) = id.split_once('/').expect("an id is <group>/<name>");
        assert!(
            list::committed(group)
                .iter()
                .any(|listed| listed.name == name),
            "{id} is an operation of the `{group}` list"
        );
    }
    assert!(list::excluded("{}")
        .expect_err("no list")
        .contains("no `excluded` list"));
    assert!(
        list::excluded(r#"{ "excluded": [ { "why": "threads" } ] }"#)
            .expect_err("no id")
            .contains("entry 0 has no `id` string")
    );
}

/// The committed files are read where the process finds the crate: where
/// cargo built it unless `TINKER_BENCH_CRATE_DIR` says otherwise, as a wasm
/// leg does. Unset here, so every read is the checkout's own.
#[test]
fn a_committed_file_is_read_under_the_crate_where_cargo_built_it() {
    assert!(std::env::var_os(inputs::CRATE_DIR).is_none());
    assert_eq!(
        inputs::in_tree("benches/baseline.json"),
        Path::new(env!("CARGO_MANIFEST_DIR")).join("benches/baseline.json")
    );
    assert!(inputs::in_tree("benches/wasm.json").is_file());
}

#[test]
fn every_group_file_has_a_committed_list() {
    let benches = Path::new(env!("CARGO_MANIFEST_DIR")).join("benches");
    let mut groups: Vec<String> = std::fs::read_dir(&benches)
        .expect("the bench directory")
        .map(|entry| entry.expect("an entry").path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "rs"))
        .filter_map(|path| Some(path.file_stem()?.to_str()?.to_string()))
        .collect();
    groups.sort();
    assert!(groups.len() > 10, "the group files: {groups:?}");
    for group in &groups {
        let listed = list::committed(group);
        assert!(!listed.is_empty(), "the `{group}` list holds operations");
        for operation in &listed {
            assert!(
                ["none", "pages", "pixels", "bytes", "outlines"].contains(&operation.unit.as_str()),
                "{group}/{}: the unit `{}`",
                operation.name,
                operation.unit
            );
            assert!(operation.per_iteration > 0, "{group}/{}", operation.name);
        }
    }
}

/// **The column face shapes its paragraph as a column** (FT-07b.9a): the
/// paragraph `shape a vertical paragraph` times is a thousand characters,
/// every one of them a glyph of the face generated for it; set as a column it
/// stands runs upright — its ideographs, kana and full-width digits — and
/// sideways — its Latin words and number — with no `.notdef` and no metric
/// synthesized, its comma and stop in their vertical forms wherever they stand
/// upright; and both generators write the same bytes every time.
#[test]
fn the_column_face_shapes_its_paragraph_as_a_column() {
    use tinker_pdf_shape::bidi::BaseDirection;
    use tinker_pdf_shape::{Orientation, Shaper};

    let text = inputs::vertical_paragraph();
    assert_eq!(text.chars().count(), 1000);
    assert_eq!(text, inputs::vertical_paragraph(), "seeded");
    let bytes = inputs::column_face();
    assert_eq!(bytes, inputs::column_face(), "by formula");
    let face = tinker_pdf_font::Sfnt::parse(&bytes).expect("the face parses");
    for c in text.chars() {
        assert!(
            face.glyph_for_char(c).is_some_and(|glyph| glyph != 0),
            "{c:?} is a glyph of the face"
        );
    }

    let runs = Shaper::new(&face)
        .shape_text_vertical(&text, BaseDirection::Auto)
        .1;
    for stands in [Orientation::Upright, Orientation::Sideways] {
        assert!(
            runs.iter().any(|run| run.orientation() == stands),
            "a run standing {stands:?}"
        );
    }
    assert!(
        runs.iter()
            .flat_map(|run| run.glyphs())
            .all(|glyph| glyph.glyph != 0),
        "no .notdef"
    );
    assert!(
        runs.iter().all(|run| run.warnings().is_empty()),
        "the face carries every metric a column reads"
    );
    for c in ['、', '。'] {
        assert!(text.contains(c), "the paragraph holds {c}");
        let horizontal = face.glyph_for_char(c).expect("a glyph of the face");
        assert!(
            runs.iter()
                .filter(|run| run.orientation() == Orientation::Upright)
                .flat_map(|run| run.glyphs())
                .all(|glyph| glyph.glyph != horizontal),
            "{c} stands upright in its vertical form"
        );
    }
}

/// **The variable faces hold the instances the fonts group names**
/// (FT-05.17a): `inputs::variable_face` reads the two faces
/// `tinker-pdf-font` commits for its variation tests, and the fifth named
/// instance of each, which the group's four variable operations draw and
/// write, is the one their names give — `Condensed Bold`, `wght` 700 and
/// `wdth` 75, in the `glyf` face, and `Wide Black`, `wght` 900 and `wdth`
/// 125, in the CFF2 face — standing away from the face's default. Each face
/// has the glyphs the operations count, every one of them outlined there
/// and all but the space drawing contours, and its instance is written as a
/// face with no variation table, its outlines in `glyf` or `CFF `. The two
/// static-instance operations' lists count a whole number of the face's
/// bytes an iteration.
#[test]
fn the_variable_faces_hold_the_instances_the_fonts_group_names() {
    use tinker_pdf_font::cff::Machine;
    use tinker_pdf_font::variation::gvar::Gvar;
    use tinker_pdf_font::variation::{DesignSpace, Fixed, Instance};
    use tinker_pdf_font::{glyf, instance, Cff, Cff2, Outline, Sfnt};

    let listed = list::committed("fonts");
    let bytes_listed = |name: &str| {
        listed
            .iter()
            .find(|operation| operation.name == name)
            .unwrap_or_else(|| panic!("the fonts list holds `{name}`"))
            .per_iteration
    };
    for (file, glyphs, coordinates, outlines, written) in [
        (
            "variable-glyf.ttf",
            8u16,
            vec![700, 75, 0, 12],
            *b"glyf",
            "a static Condensed Bold instance of variable-glyf.ttf",
        ),
        (
            "variable-cff2.otf",
            7,
            vec![900, 125],
            *b"CFF ",
            "a static Wide Black instance of variable-cff2.otf",
        ),
    ] {
        let bytes = inputs::variable_face(file);
        let face = Sfnt::parse(&bytes).unwrap_or_else(|| panic!("{file} parses"));
        assert_eq!(face.glyph_count(), Some(glyphs), "{file}'s glyphs");
        let space = DesignSpace::read(&face).expect("its design space is read");
        let named = space
            .instances()
            .get(4)
            .unwrap_or_else(|| panic!("{file} names a fifth instance"));
        let expected: Vec<Fixed> = coordinates
            .iter()
            .map(|&value| Fixed::from_int(value))
            .collect();
        assert_eq!(named.coordinates, expected, "{file}'s fifth instance");
        let location = space
            .location(&Instance::Named(4))
            .expect("the instance is located");
        assert!(
            !location.is_default(),
            "{file}'s instance is not its default"
        );

        // Every glyph outlined at the instance, all but the space drawing.
        let drawn: Vec<bool> = if let Some(table) = face.table(u32::from_be_bytes(*b"CFF2")) {
            let cff2 = Cff2::parse(table).expect("the CFF2 table parses");
            let blends = cff2
                .blends_in(&space, &location)
                .expect("the store's axes are fvar's");
            let mut machine = Machine::new();
            let mut outline = Outline::default();
            (0..glyphs)
                .map(|glyph| {
                    cff2.outline_with(glyph, &blends, &mut outline, &mut machine)
                        .unwrap_or_else(|error| panic!("{file}'s glyph {glyph}: {error}"));
                    !outline.is_empty()
                })
                .collect()
        } else {
            let gvar = Gvar::read(&face, &space)
                .expect("gvar is read")
                .expect("the face carries gvar");
            (0..glyphs)
                .map(|glyph| {
                    !glyf::outline_at(&face, glyph, Some(&gvar), &location)
                        .unwrap_or_else(|error| panic!("{file}'s glyph {glyph}: {error}"))
                        .is_empty()
                })
                .collect()
        };
        let space_glyph = usize::from(face.glyph_for_char(' ').expect("a space"));
        for (glyph, draws) in drawn.iter().enumerate() {
            assert_eq!(
                *draws,
                glyph != space_glyph,
                "{file}'s glyph {glyph} at the instance, the space alone drawing nothing"
            );
        }

        // The instance written static, with no variation table.
        let static_bytes = instance::instantiate(&bytes, &Instance::Named(4))
            .unwrap_or_else(|error| panic!("{file}'s instance: {error:?}"));
        let static_face = Sfnt::parse(&static_bytes).expect("the instance parses");
        assert_eq!(static_face.glyph_count(), Some(glyphs), "{file}'s instance");
        assert!(static_face.table(u32::from_be_bytes(outlines)).is_some());
        for tag in instance::DROPPED.iter().chain([b"CFF2"]) {
            assert!(
                static_face.table(u32::from_be_bytes(*tag)).is_none(),
                "{file}'s instance carries no {}",
                String::from_utf8_lossy(tag)
            );
        }
        if outlines == *b"CFF " {
            let cff = Cff::parse(
                static_face
                    .table(u32::from_be_bytes(outlines))
                    .expect("CFF"),
            )
            .expect("the instance's CFF parses");
            assert_eq!(cff.glyph_count(), usize::from(glyphs));
        }

        // An iteration of the static-instance operation writes the face a
        // whole number of times.
        let per_iteration = bytes_listed(written);
        let size = u64::try_from(bytes.len()).expect("a small face");
        assert_eq!(per_iteration % size, 0, "`{written}` counts whole faces");
        assert!(per_iteration / size >= 1, "`{written}` writes the face");
    }
}

/// **The hyphenated book is a page a chapter, and breaks at its
/// dictionary's points** (FT-15.8): `inputs::hyphenated_book` writes the same
/// bytes every time, and at the layout group's box its ten chapters open to
/// ten pages. A hyphen stands only at a line's end, so the text holds none of
/// its own; in a build with the `hyphenation` feature at least one line ends
/// in one, at an automatic point, which is what the operation times, and
/// without it none does, the book then set as `manual`.
#[cfg(feature = "epub")]
#[test]
fn the_hyphenated_book_is_a_page_a_chapter_and_breaks_at_its_points() {
    use tinker_pdf::{Document, OpenOptions};

    let bytes = inputs::hyphenated_book(10);
    assert_eq!(bytes, inputs::hyphenated_book(10), "seeded");
    let doc =
        Document::open_with(bytes, &OpenOptions::at_page(432.0, 648.0)).expect("the book opens");
    assert_eq!(doc.page_count(), 10, "a page a chapter");
    let lines: Vec<String> = doc
        .pages()
        .iter()
        .flat_map(|page| {
            page.text()
                .lines()
                .iter()
                .map(|line| line.text.trim_end().to_string())
                .collect::<Vec<_>>()
        })
        .collect();
    assert!(!lines.is_empty(), "the book draws text");
    for line in &lines {
        assert!(
            !line.trim_end_matches('-').contains('-'),
            "a hyphen inside a line, which the book's words do not hold: {line:?}"
        );
    }
    let ends = lines.iter().filter(|line| line.ends_with('-')).count();
    if cfg!(feature = "hyphenation") {
        assert!(ends > 0, "no line ends at an automatic point: {lines:?}");
    } else {
        assert_eq!(
            ends, 0,
            "a line broke inside a word with no dictionary: {lines:?}"
        );
    }
}

/// Every member of the collection the fonts group describes is described as it
/// was written: its family by region, its subfamily, weight and slope, its
/// region's code page, and every character it maps to more than a blank glyph.
/// The member the operation writes out is described alike as a face of its own.
#[test]
fn the_collection_is_described_as_each_member_was_written() {
    use tinker_pdf::{describe_faces, face_of_member, FaceDescription};

    let bytes = inputs::collection();
    assert_eq!(bytes, inputs::collection(), "by formula");
    let faces = describe_faces(&bytes);
    assert_eq!(faces.len(), inputs::COLLECTION_MEMBERS);
    for (index, face) in faces.iter().enumerate() {
        let (weight, name, italic, region, bit) = inputs::collection_member(index);
        let family = format!("Bench Collection {region}");
        let style = match (name, italic) {
            ("Regular", true) => "Italic".to_string(),
            (name, true) => format!("{name} Italic"),
            (name, false) => name.to_string(),
        };
        assert_eq!(
            *face,
            FaceDescription {
                index: u32::try_from(index).expect("64 members"),
                full_name: Some(format!("{family} {style}")),
                postscript_name: Some(format!("{family}-{style}").replace(' ', "")),
                family: Some(family),
                subfamily: Some(style),
                weight_class: Some(weight),
                italic: Some(italic),
                fixed_pitch: Some(false),
                panose: Some(inputs::member_panose(weight)),
                family_class: Some(0x0801),
                code_page_ranges: Some([1 | 1 << bit, 0]),
                unicode_ranges: Some([0x0287, 1 << 27, 0, 0]),
                drawn: inputs::COLLECTION_DRAWN.to_vec(),
            }
        );
    }
    let member = inputs::COLLECTION_MEMBER;
    let written = face_of_member(&bytes, member).expect("the member is written out");
    let alone = describe_faces(&written);
    assert_eq!(alone.len(), 1, "a face of its own");
    assert_eq!(
        alone[0],
        FaceDescription {
            index: 0,
            ..faces[usize::try_from(member).expect("a member")].clone()
        }
    );
}

/// The Type 42 program the fonts group reads is Liberation Serif Regular
/// wrapped whole, every glyph named: what its strings reassemble is the face,
/// byte for byte.
#[test]
fn the_type_42_program_wraps_the_face_whole() {
    use tinker_pdf_font::{Sfnt, Type42};

    let face = inputs::serif();
    let glyphs = Sfnt::parse(&face)
        .and_then(|sfnt| sfnt.glyph_count())
        .expect("the face's glyphs");
    let program = inputs::type42_program(&face, glyphs);
    assert_eq!(program, inputs::type42_program(&face, glyphs), "by formula");
    let type42 = Type42::parse(&program).expect("the program parses");
    assert!(type42.face() == face, "the face it wraps");
    assert_eq!(type42.charstring_count(), usize::from(glyphs));
    assert_eq!(type42.procedure_count(), 0);
    assert_eq!(type42.glyph_for_name(b".notdef"), Some(0));
    assert_eq!(type42.glyph_for_name(b"g2601"), Some(2601));
}

/// The multiple-master program the fonts group instances blends its every
/// glyph: at the design vector each stands between its masters, elsewhere
/// than the program's own default instance draws it, by weights computed here
/// from the blend design.
#[test]
fn the_multiple_master_program_blends_every_glyph() {
    use tinker_pdf_font::Type1;

    let program = inputs::multiple_master_program();
    assert_eq!(program, inputs::multiple_master_program(), "by formula");
    let standing = Type1::parse(&program).expect("the program parses");
    assert!(standing.is_multiple_master());
    assert_eq!(standing.glyph_count(), inputs::MULTIPLE_MASTER_GLYPHS);
    let mut instanced = standing.clone();
    let instance = instanced
        .instance(&inputs::MULTIPLE_MASTER_AT)
        .expect("the design vector is instanced");
    // 500 of 100 to 900 is half way, and 700 of 400 at 0.5 to 1000 at 1
    // three quarters: a master at a corner weighs the product of its axes.
    assert_eq!(instance.weights, [0.125, 0.125, 0.375, 0.375]);
    assert!(!instance.clamped, "inside both axes' maps");
    for glyph in 0..standing.glyph_count() {
        let glyph = u16::try_from(glyph).expect("a glyph index");
        let (default, at) = (standing.outline(glyph), instanced.outline(glyph));
        assert!(default.is_some() && at.is_some(), "glyph {glyph} outlines");
        assert_eq!(
            default != at,
            glyph != 0,
            "glyph {glyph} moves with the instance, and .notdef draws nothing"
        );
    }
}

/// The face the fonts group justifies its Arabic paragraph in maps every
/// character of it, and fills a line of it by both halves of the justify call:
/// its `JSTF`'s one priority widens each space by 20 units, and kashida
/// inserts its tatweel, 250 wide, at the joins of its words.
#[test]
fn the_kashida_face_fills_a_line_of_the_arabic_paragraph() {
    use tinker_pdf_font::Sfnt;
    use tinker_pdf_shape::bidi::BaseDirection;
    use tinker_pdf_shape::shape::itemize;
    use tinker_pdf_shape::Shaper;

    let text = inputs::arabic_paragraph();
    let bytes = inputs::kashida_face();
    let face = Sfnt::parse(&bytes).expect("the face parses");
    for c in text.chars() {
        assert!(
            face.glyph_for_char(c).is_some_and(|glyph| glyph != 0),
            "{c:?} is a glyph of the face"
        );
    }
    let words: Vec<&str> = text.split(' ').take(12).collect();
    let line = words.join(" ");
    let shaper = Shaper::new(&face);
    let (paragraph, shaped) = shaper.shape_text(&line, BaseDirection::Auto);
    let runs = itemize(&line, &paragraph);
    assert_eq!((runs.len(), shaped.len()), (1, 1), "one run of Arabic");
    let width = 1_500;
    let justified = shaper.justify(&line, &runs[0], &shaped[0], width);
    assert_eq!(justified.priority(), Some(0), "the face's priority");
    assert!(justified.inserted() > 0, "kashida");
    let inserted = i32::try_from(justified.inserted()).expect("a few");
    assert_eq!(
        justified.taken(),
        20 * 11 + 250 * inserted,
        "eleven spaces widened and {inserted} tatweels"
    );
    assert!(
        (0..250).contains(&(width - justified.taken())),
        "{} units left",
        width - justified.taken()
    );
}

/// The paragraph the fonts group shapes through a Graphite face takes Awami
/// Nastaliq's every kind of pass: its substitutions give it glyphs the face
/// maps no character of it to, its positioning sets glyphs off the baseline,
/// and its collision avoidance moves glyphs from where a run left without it
/// stands them. Nothing is refused but a collision there is no room to clear.
#[test]
fn the_graphite_face_runs_every_kind_of_pass_over_its_paragraph() {
    use std::collections::BTreeSet;
    use tinker_pdf_font::Sfnt;
    use tinker_pdf_shape::bidi::BaseDirection;
    use tinker_pdf_shape::graphite::Refusal;
    use tinker_pdf_shape::{Limits, ShapedGlyph, Shaper, Warning};

    let text = inputs::graphite_paragraph();
    assert_eq!(text.chars().count(), 200);
    assert!(
        inputs::arabic_paragraph().starts_with(&text),
        "the Arabic paragraph's words"
    );
    let bytes = inputs::shape_face("graphite/AwamiNastaliq-Regular.ttf");
    let face = Sfnt::parse(&bytes).expect("the face parses");
    let shaped = |shaper: Shaper<'_>| -> (Vec<ShapedGlyph>, Vec<Refusal>) {
        let runs = shaper.shape_text(&text, BaseDirection::Auto).1;
        let refused = runs
            .iter()
            .flat_map(|run| run.warnings())
            .map(|warning| match warning {
                Warning::Graphite { refusal } => *refusal,
                other => panic!("no Graphite refusal: {other:?}"),
            })
            .collect();
        (
            runs.iter().flat_map(|run| run.glyphs().to_vec()).collect(),
            refused,
        )
    };
    let (glyphs, refused) = shaped(Shaper::new(&face));
    assert!(
        refused
            .iter()
            .all(|refusal| matches!(refusal, Refusal::CollisionUnresolved { .. })),
        "{refused:?}"
    );
    assert!(glyphs.iter().all(|glyph| glyph.glyph != 0), "no .notdef");
    let typed: BTreeSet<u16> = text
        .chars()
        .filter_map(|c| face.glyph_for_char(c))
        .collect();
    let substituted = glyphs
        .iter()
        .filter(|glyph| !typed.contains(&glyph.glyph))
        .count();
    assert!(substituted > 100, "{substituted} glyphs substituted");
    let lifted = glyphs.iter().filter(|glyph| glyph.y_offset != 0).count();
    assert!(lifted > 100, "{lifted} glyphs off the baseline");

    // The same run with no slot pair to spend on collisions: the passes
    // before it stand, and what differs is what it moved.
    let limits = Limits {
        max_collision_work: 0,
        ..Limits::for_glyphs(text.chars().count())
    };
    let (unmoved, refused) = shaped(Shaper::new(&face).with_limits(limits));
    assert!(
        refused.contains(&Refusal::CollisionWorkExceeded),
        "{refused:?}"
    );
    assert_eq!(unmoved.len(), glyphs.len(), "one stream of glyphs");
    let moved = unmoved.iter().zip(&glyphs).filter(|(a, b)| a != b).count();
    assert!(moved > 20, "{moved} glyphs moved out of collision");
}

/// The paragraph the fonts group shapes through an AAT face meets every
/// subtable of its chain and of its `kerx`, and its `trak`: each does to a
/// word of it what `aat_face` says it does, and the paragraph holds what each
/// of them leaves, with nothing refused.
#[test]
fn the_aat_face_runs_every_subtable_type_over_its_paragraph() {
    use tinker_pdf_font::Sfnt;
    use tinker_pdf_shape::bidi::BaseDirection;
    use tinker_pdf_shape::{ShapedGlyph, Shaper, Tag};

    let text = inputs::aat_paragraph();
    assert_eq!(text.chars().count(), 1000);
    assert_eq!(text, inputs::aat_paragraph(), "seeded");
    let bytes = inputs::aat_face();
    assert_eq!(bytes, inputs::aat_face(), "by formula");
    let face = Sfnt::parse(&bytes).expect("the face parses");
    let shaped = |shaper: Shaper<'_>, text: &str| -> Vec<ShapedGlyph> {
        let runs = shaper.shape_text(text, BaseDirection::Auto).1;
        for run in &runs {
            assert!(run.warnings().is_empty(), "{text}: {:?}", run.warnings());
        }
        runs.iter().flat_map(|run| run.glyphs().to_vec()).collect()
    };
    let of = |c: char| face.glyph_for_char(c).expect("a character the face maps");
    // The forms after the characters' glyphs: three swashes, `fi`, `fl`, two
    // alternates and the connector.
    let form = |n: u16| of('\u{301}') + 1 + n;
    let glyphs = |text: &str| -> Vec<u16> {
        shaped(Shaper::new(&face), text)
            .iter()
            .map(|glyph| glyph.glyph)
            .collect()
    };
    assert_eq!(glyphs("own"), [of('o'), form(1), of('n')], "contextual");
    assert_eq!(glyphs("fi"), [form(3)], "ligature");
    assert_eq!(glyphs("fl"), [form(4)], "ligature");
    assert_eq!(glyphs("gy"), [form(5), form(6)], "noncontextual");
    assert_eq!(glyphs("re"), [of('e'), of('r')], "rearrangement");
    assert_eq!(glyphs("us"), [of('u'), form(7), of('s')], "insertion");

    // What `kerx` moves each glyph's advance by, and where it stands a mark.
    let unkerned = [(Tag::new(b"kern"), 0)];
    let kerning = |text: &str| -> Vec<(i32, i32, i32)> {
        let kerned = shaped(Shaper::new(&face), text);
        let plain = shaped(Shaper::new(&face).with_settings(&unkerned), text);
        kerned
            .iter()
            .zip(&plain)
            .map(|(a, b)| {
                (
                    a.x_advance - b.x_advance,
                    a.x_offset - b.x_offset,
                    a.y_offset - b.y_offset,
                )
            })
            .collect()
    };
    let along = |text: &str| -> i32 { kerning(text).iter().map(|&(x, _, _)| x).sum() };
    assert_eq!(along("av"), -60, "ordered pairs");
    assert_eq!(along("to"), -45, "classes");
    assert_eq!(along("ox"), -25, "an index array");
    assert_eq!(along("th"), -20, "context: both of its values");
    assert_eq!(kerning("a\u{301}")[1].2, 540 - 520, "coordinates");

    // The normal track at 12 points, on a glyph nothing else moves.
    let advance = i32::from(face.advance(of('s')).expect("an advance"));
    let tracked = shaped(Shaper::new(&face).with_size(12 << 16), "s");
    assert_eq!(tracked[0].x_advance, advance + 20, "tracked");

    let paragraph = shaped(Shaper::new(&face).with_size(12 << 16), &text);
    assert!(paragraph.iter().all(|glyph| glyph.glyph != 0), "no .notdef");
    let count = |of: &dyn Fn(&ShapedGlyph) -> bool| paragraph.iter().filter(|g| of(g)).count();
    for n in 0..8 {
        assert!(count(&|glyph| glyph.glyph == form(n)) > 0, "form {n}");
    }
    assert!(count(&|glyph| glyph.y_offset != 0) > 3, "marks attached");
    let turned = paragraph
        .windows(2)
        .filter(|pair| pair[0].glyph == of('e') && pair[1].glyph == of('r'))
        .count();
    assert!(turned > 3, "{turned} rearranged");
}

/// The paragraph the fonts group shapes at a variable instance reads every
/// part of the generated face's variation data there: letters taken to their
/// `rvrn` alternates, `fi` joined, every advance moved by `HVAR`, pairs kerned
/// by deltas and marks stood on moved anchors, with nothing refused.
#[test]
fn the_varied_face_shapes_its_paragraph_otherwise_at_its_instance() {
    use tinker_pdf_font::variation::{DesignSpace, Instance, UserCoordinate};
    use tinker_pdf_font::Sfnt;
    use tinker_pdf_shape::bidi::BaseDirection;
    use tinker_pdf_shape::{ShapedGlyph, Shaper};

    let text = inputs::varied_paragraph();
    assert_eq!(text.chars().count(), 1000);
    assert_eq!(text, inputs::varied_paragraph(), "seeded");
    let bytes = inputs::varied_face();
    assert_eq!(bytes, inputs::varied_face(), "by formula");
    let face = Sfnt::parse(&bytes).expect("the face parses");
    let space = DesignSpace::read(&face).expect("its design space is read");
    let user = inputs::VARIED_AT
        .iter()
        .map(|&(tag, value)| UserCoordinate::new(tag, value))
        .collect();
    let at = space
        .location(&Instance::User(user))
        .expect("the face has the axes");
    assert!(
        at.coordinates().iter().all(|&coordinate| coordinate != 0),
        "off both axes' defaults: {:?}",
        at.coordinates()
    );

    let shaped = |shaper: Shaper<'_>| -> Vec<ShapedGlyph> {
        let runs = shaper.shape_text(&text, BaseDirection::Auto).1;
        for run in &runs {
            assert!(run.warnings().is_empty(), "{:?}", run.warnings());
        }
        runs.iter().flat_map(|run| run.glyphs().to_vec()).collect()
    };
    let standing = shaped(Shaper::new(&face));
    let instance = shaped(Shaper::new(&face).with_coordinates(at.coordinates()));
    assert_eq!(standing.len(), instance.len(), "one paragraph");
    assert!(
        instance.iter().all(|glyph| glyph.glyph != 0),
        "every character is one the face maps"
    );
    let moved = |of: &dyn Fn(&ShapedGlyph, &ShapedGlyph) -> bool| {
        standing
            .iter()
            .zip(&instance)
            .filter(|(a, b)| of(a, b))
            .count()
    };
    let alternated = moved(&|a, b| a.glyph != b.glyph);
    let widened = moved(&|a, b| a.x_advance != b.x_advance);
    let lifted = moved(&|a, b| a.y_offset != b.y_offset);
    assert!(alternated > 100, "{alternated} letters took an alternate");
    assert!(widened > 700, "{widened} advances moved");
    assert!(lifted > 20, "{lifted} marks moved with their anchors");
    // Each glyph's kerning is its advance less what it takes with `kern` off;
    // where a pair is kerned by one amount standing and by another at the
    // instance, its delta set moved it.
    let unkerned = [(tinker_pdf_shape::Tag::new(b"kern"), 0)];
    let kerning = |shaped: &[ShapedGlyph], plain: &[ShapedGlyph]| -> Vec<i32> {
        shaped
            .iter()
            .zip(plain)
            .map(|(kerned, plain)| kerned.x_advance - plain.x_advance)
            .collect()
    };
    let standing_kerns = kerning(
        &standing,
        &shaped(Shaper::new(&face).with_settings(&unkerned)),
    );
    let instance_kerns = kerning(
        &instance,
        &shaped(
            Shaper::new(&face)
                .with_coordinates(at.coordinates())
                .with_settings(&unkerned),
        ),
    );
    let rekerned = standing_kerns
        .iter()
        .zip(&instance_kerns)
        .filter(|(a, b)| **a != 0 && **b != 0 && a != b)
        .count();
    assert!(rekerned > 50, "{rekerned} pairs kerned by another amount");
    assert!(
        instance.len() < 1000,
        "`fi` joins: {} glyphs of 1000 characters",
        instance.len()
    );
}

/// The render group's hinted page is one its face hints: the text page's text
/// in Liberation Sans, whose instructions fit its 9 pt type at 72 dpi. The
/// text page's own face, Liberation Serif, asks its `gasp` for no
/// grid-fitting there, so that page draws alike with hinting off and on, and
/// an operation over it would time no hinting.
#[test]
fn the_sans_text_page_is_hinted_at_72_dpi_where_the_text_page_is_not() {
    use tinker_pdf::{Document, Hinting};

    let drawn = |bytes: Vec<u8>, name: &str| {
        let doc = Document::open(bytes).expect("the page opens");
        assert!(
            doc.fonts()
                .iter()
                .any(|font| font.name == name && font.program.is_some()),
            "the page embeds {name}"
        );
        let page = doc.page(0).expect("a page");
        let off = page.render(&RenderOptions::at_dpi(72.0));
        let on = page.render(&RenderOptions {
            hinting: Hinting::Font,
            ..RenderOptions::at_dpi(72.0)
        });
        assert!(off.warnings.is_empty(), "{name}: {:?}", off.warnings);
        assert!(on.warnings.is_empty(), "{name}: {:?}", on.warnings);
        (page.text().plain_text(), off.data != on.data)
    };
    let (text, moved) = drawn(inputs::dense(1, 0), "LiberationSerif");
    assert!(
        !moved,
        "Liberation Serif is not hinted at 9 pixels an em, and the text page moved"
    );
    let (sans, moved) = drawn(inputs::dense_sans(1, 0), "LiberationSans");
    assert!(
        moved,
        "Liberation Sans is hinted at 9 pixels an em, and its page did not move"
    );
    assert_eq!(sans, text, "one text in two faces");
}

/// The book the layout group opens through the fallback faces holds a sample
/// of every script they serve, and each is drawn in one of them: the document
/// it opens to counts no character without a glyph or a code, embeds a face
/// for nearly every sample, and draws with nothing to report.
#[cfg(all(feature = "epub", feature = "fallback-fonts"))]
#[test]
fn the_scripts_book_is_drawn_in_the_fallback_faces() {
    use tinker_pdf::{Document, OpenOptions};

    let samples = inputs::script_samples();
    assert!(samples.len() > 150, "{} scripts", samples.len());
    for (code, sample) in &samples {
        let letters = sample.chars().count();
        let name = String::from_utf8_lossy(code);
        assert!(
            (1..=inputs::SCRIPT_LETTERS).contains(&letters),
            "{name}: {letters} letters"
        );
        let cjk = inputs::CJK_SCRIPTS.contains(code);
        assert!(!cjk, "{name}: another group's faces draw it");
    }
    let doc = Document::open_with(inputs::scripts_book(), &OpenOptions::at_page(432.0, 648.0))
        .expect("the book opens");
    let warnings = doc.archive().expect("a synthesised document").warnings();
    assert!(warnings.is_empty(), "{warnings:?}");
    let embedded = doc
        .fonts()
        .iter()
        .filter(|font| font.program.is_some())
        .count();
    assert!(embedded > 150, "{embedded} faces embedded");
    let drawn: String = doc
        .pages()
        .iter()
        .map(|page| page.text().plain_text())
        .collect();
    let read = |text: &str| -> usize { text.chars().filter(|c| !c.is_whitespace()).count() };
    let written: usize = samples.iter().map(|(_, sample)| read(sample)).sum();
    assert_eq!(read(&drawn), written, "every letter of it is on a page");
    for page in doc.pages() {
        let drawn = page.render(&RenderOptions::at_dpi(72.0));
        assert!(drawn.warnings.is_empty(), "{:?}", drawn.warnings);
    }
}

/// The page whose images the encode group writes as files holds one of each
/// kind: the JPEG, the fax in its TIFF and the JBIG2 segments leave as they
/// were coded, and the sixteen-bit samples as a PNG of the same samples at
/// that depth, their soft mask its alpha.
#[test]
fn the_page_of_images_leaves_as_a_file_of_each_kind() {
    use tinker_pdf::{Document, ImageFileKind as Kind};

    let coded = inputs::kinds_of_image();
    let doc = Document::open(inputs::kinds_of_image_page()).expect("it opens");
    let page = doc.page(0).expect("a page");
    let files: Vec<_> = page
        .image_files()
        .into_iter()
        .map(|file| file.expect("each image has a file"))
        .collect();
    let kinds: Vec<Kind> = files.iter().map(|file| file.kind).collect();
    assert_eq!(kinds, [Kind::Jpeg, Kind::Tiff, Kind::Jbig2, Kind::Png]);
    for file in &files {
        assert!(file.not_carried.is_empty(), "{:?}", file.kind);
    }
    let holds = |file: &[u8], part: &[u8]| file.windows(part.len()).any(|bytes| bytes == part);
    assert!(files[0].bytes == coded.jpeg, "the JPEG as it stands");
    assert!(holds(&files[1].bytes, &coded.fax), "the fax's strip");
    // Every segment but the end of page, which a file orders after them.
    let segments = &coded.region[..coded.region.len() - 11];
    assert!(holds(&files[2].bytes, segments), "the region's segments");

    let png =
        tinker_pdf_filters::png_decode(&files[3].bytes, &tinker_pdf_filters::Limits::new(1 << 24))
            .expect("the PNG decodes");
    assert_eq!((png.width, png.height), coded.photo);
    assert_eq!(png.bits_per_component, 16);
    let with_alpha: Vec<u8> = coded
        .samples
        .chunks(6)
        .zip(coded.mask.chunks(2))
        .flat_map(|(rgb, alpha)| [rgb, alpha].concat())
        .collect();
    assert!(png.data == with_alpha, "the samples, the mask their alpha");
}

/// The page whose annotations the text group reads carries one of each subtype
/// `annotation_text.rs`'s fixture page does, and each reads, character for
/// character and box for box, as its appearance reads where the document's
/// second page draws it.
#[test]
fn the_annotated_page_reads_as_the_page_that_draws_its_forms() {
    use tinker_pdf::Document;

    assert_eq!(inputs::ANNOTATION_SUBTYPES, annotation_support::SUBTYPES);
    let doc = Document::open(inputs::annotated_kinds()).expect("it opens");
    let (annotated, drawn) = (doc.page(0).expect("a page"), doc.page(1).expect("a page"));
    assert_eq!(
        annotated.annotations().len(),
        inputs::ANNOTATION_SUBTYPES.len()
    );
    assert_eq!(annotated.text().plain_text(), "", "the page draws nothing");
    let characters = |text: &tinker_pdf::TextPage| -> Vec<(String, tinker_pdf::Quad)> {
        let lines = text.lines();
        let chars = lines.iter().flat_map(|line| &line.chars);
        chars.map(|c| (c.text.clone(), c.quad)).collect()
    };
    let read: Vec<_> = (0..inputs::ANNOTATION_SUBTYPES.len())
        .flat_map(|index| {
            let text = annotated.annotation_text(index).expect("an appearance");
            assert_eq!(text.lines().len(), 5, "annotation {index}");
            characters(&text)
        })
        .collect();
    let drawn = characters(&drawn.text());
    assert_eq!(read.len(), drawn.len(), "one text");
    for (at, ((c, quad), (d, other))) in read.iter().zip(&drawn).enumerate() {
        let near =
            |(x, y): (f64, f64), (u, v): (f64, f64)| (x - u).abs() < 1e-9 && (y - v).abs() < 1e-9;
        assert!(
            c == d && near(quad.ll, other.ll) && near(quad.ur, other.ur),
            "character {at}: {c:?} {quad:?} against {d:?} {other:?}"
        );
    }
}

/// The pages the text group's document searches cross hold their words on the
/// first page and the last and on none between, so a search from either end
/// reads every page between its two hits.
#[test]
fn the_bookended_pages_hold_their_words_first_and_last() {
    use tinker_pdf::{Document, DocumentSearchOptions, HitPlace, SearchPosition};

    let doc = Document::open(inputs::bookended(4, 0)).expect("it opens");
    let on: Vec<u32> = doc
        .pages()
        .iter()
        .filter(|page| page.text().plain_text().contains(inputs::BOOKEND))
        .map(tinker_pdf::Page::index)
        .collect();
    assert_eq!(on, [0, 3]);
    let page = |hit: tinker_pdf::SearchHit| match hit.place {
        HitPlace::Pages(pages) => pages[0].page,
        other => panic!("a hit in the page text, not {other:?}"),
    };
    let options = DocumentSearchOptions::default();
    let mut search = doc.search(inputs::BOOKEND, &options);
    let forwards: Vec<u32> = search.by_ref().map(page).collect();
    assert_eq!(forwards, [0, 3]);
    search.seek(SearchPosition::end());
    let backwards: Vec<u32> = std::iter::from_fn(|| search.previous()).map(page).collect();
    assert_eq!(backwards, [3, 0]);
}

/// The ruled pages the text group reads the text model of hold the dense
/// pages' text and, beside it, each kind of decoration the model finds: an
/// underline, a highlight and a strike-out where the page draws one, and the
/// margin's rule, drawn in seventy pieces, one block.
#[test]
fn the_ruled_pages_are_the_dense_text_decorated() {
    use tinker_pdf::{CharFlags, Document, ModelOptions, VectorFlags};

    let plain = Document::open(inputs::dense(2, 0)).expect("it opens");
    let ruled = Document::open(inputs::ruled(2, 0)).expect("it opens");
    let model = ruled.text_model(0..2, &ModelOptions::default());
    assert_eq!(model.pages.len(), 2);
    for (page, dense) in model.pages.iter().zip(plain.pages()) {
        assert!(page.warnings.is_empty(), "{:?}", page.warnings);
        assert_eq!(page.text.plain_text(), dense.text().plain_text());
        let carry = |flag: VectorFlags| {
            let vectors = page.vectors.iter();
            vectors.filter(|v| v.flags.contains(flag)).count()
        };
        assert_eq!(page.vectors.len(), 48);
        assert_eq!(
            [
                carry(VectorFlags::UNDERLINE),
                carry(VectorFlags::HIGHLIGHT),
                carry(VectorFlags::STRIKE_OUT),
                carry(VectorFlags::STROKED),
            ],
            [23, 14, 10, 1],
            "the underlines, highlights, strike-outs and the margin's rule"
        );
        let flagged = |flag: CharFlags| {
            let lines = page.text.lines();
            let with = lines
                .iter()
                .filter(|line| line.chars.iter().any(|c| c.flags.contains(flag)));
            with.count()
        };
        assert_eq!(flagged(CharFlags::UNDERLINE), 23, "lines underlined");
        assert_eq!(flagged(CharFlags::STRIKE_OUT), 10, "lines struck out");
    }
}

/// The render group's bold italic page takes every transform metric matching
/// has, drawn through the upright regular face a host's provider answers it
/// with: every glyph it draws is moved, and the `l`, a bare stem in that
/// face, stands as tall as the font's x-height asks, as thick as its weight
/// asks, both as wide as its width asks, and leaning by its angle.
#[test]
fn the_bold_italic_page_is_emboldened_scaled_fitted_and_sheared() {
    use std::collections::BTreeMap;
    use std::sync::Arc;
    use tinker_pdf::{CommandKind, CommandStream, Document, SimpleFontProvider};
    use tinker_pdf_font::Sfnt;

    let regular = inputs::liberation("LiberationSans-Regular.ttf");
    // Each glyph's outline as the page draws it, in em, by code: its
    // operators and their numbers.
    let drawn = |matching: bool| -> BTreeMap<u32, (Vec<u8>, Vec<f64>)> {
        let page = Document::open(inputs::bold_italic_page())
            .expect("the page opens")
            .with_fonts(Arc::new(SimpleFontProvider::new(regular.clone())))
            .with_metric_matching(matching)
            .page(0)
            .expect("a page");
        let bytes = page.command_stream();
        let stream = CommandStream::parse(&bytes).expect("the stream reads");
        stream
            .records()
            .iter()
            .filter(|record| record.command_kind() == Some(CommandKind::Outline))
            .map(|record| {
                let fields = record.read();
                assert_eq!(fields.flag(3), Ok(true), "the face has the glyph");
                (
                    fields.unsigned32(2).expect("a code"),
                    (
                        fields.bytes(4).expect("operators").to_vec(),
                        fields.reals(5).expect("numbers").to_vec(),
                    ),
                )
            })
            .collect()
    };
    let (off, on) = (drawn(false), drawn(true));
    assert!(off.keys().eq(on.keys()), "one text");
    assert!(on.len() > 50, "{} glyphs drawn", on.len());
    for (code, outline) in &on {
        assert!(
            *outline != off[code] || outline.0.is_empty(),
            "code {code} is drawn as the face draws it"
        );
    }

    // `l`: a box of four points, its left and right edges and its height.
    let stem = |outlines: &BTreeMap<u32, (Vec<u8>, Vec<f64>)>| {
        let numbers = &outlines[&u32::from(b'l')].1;
        let points: Vec<(f64, f64)> = numbers.chunks(2).map(|p| (p[0], p[1])).collect();
        let top = points.iter().map(|p| p.1).fold(0.0, f64::max);
        let edges = |at: f64| {
            let row = points.iter().filter(|p| p.1 == at).map(|p| p.0);
            (
                row.clone().fold(f64::INFINITY, f64::min),
                row.fold(f64::NEG_INFINITY, f64::max),
            )
        };
        (edges(0.0), edges(top), top)
    };
    let (foot, head, height) = stem(&off);
    assert_eq!(foot, head, "the face is upright");
    let (matched_foot, matched_head, matched_height) = stem(&on);
    let sfnt = Sfnt::parse(&regular).expect("the face parses");
    let advance = sfnt.glyph_for_char('l').and_then(|g| sfnt.advance(g));
    let fit = f64::from(inputs::bold_italic_width(&sfnt, b'l'))
        / 1000.0
        / (f64::from(advance.expect("an advance")) / 2048.0);
    let near = |got: f64, want: f64, what: &str| {
        assert!((got - want).abs() < 1e-9, "{what}: {got} against {want}");
    };
    // The face's x-height is 1082 of its 2048 units, and its weight 400.
    near(matched_height / height, 0.54 / (1082.0 / 2048.0), "height");
    near(
        (matched_foot.1 - matched_foot.0) / (foot.1 - foot.0),
        700.0 / 400.0 * fit,
        "stem",
    );
    near(
        (matched_head.0 - matched_foot.0) / matched_height,
        tinker_pdf_math::tan(tinker_pdf_math::to_radians(12.0)),
        "lean",
    );
}

/// The fonts group's CFF and Type 1 hinting rows read programs whose glyphs
/// declare hints: every 8th glyph of Source Han Sans JP and every glyph of
/// the generated Type 1 program is one its hints fit at 12 pixels an em, or
/// draws nothing. The 193 committed CFF programs the group outlines are no
/// such input: next to none of their glyphs declares a stem.
#[test]
fn the_hinting_rows_programs_declare_hints_where_the_committed_ones_do_not() {
    use tinker_pdf_font::{Cff, Type1};

    let program = inputs::source_han_sans_jp();
    let cff = Cff::parse(&program).expect("Source Han Sans JP's program parses");
    assert!(cff.is_cid(), "a CID-keyed program, its zones a Font DICT's");
    let (mut read, mut fitted) = (0, 0);
    for glyph in (0..cff.glyph_count()).step_by(8) {
        let glyph = u16::try_from(glyph).expect("a glyph index");
        read += 1;
        if cff.hinted_outline(glyph, 12.0).is_some() {
            fitted += 1;
        } else {
            let outline = cff.outline(glyph).expect("a glyph of the program");
            assert!(outline.is_empty(), "glyph {glyph} draws and is not fitted");
        }
    }
    assert_eq!((read, fitted), (2243, 2241), "the glyphs read and fitted");

    let (program, _, _) = inputs::type1_program();
    let type1 = Type1::parse(&program).expect("the generated program parses");
    let mut fitted = 0;
    for glyph in 0..type1.glyph_count() {
        let glyph = u16::try_from(glyph).expect("a glyph index");
        if type1.hinted_outline(glyph, 12.0).is_some() {
            fitted += 1;
        } else {
            let outline = type1.outline(glyph).expect("a glyph of the program");
            assert!(outline.is_empty(), "glyph {glyph} draws and is not fitted");
        }
    }
    assert_eq!((type1.glyph_count(), fitted), (96, 94), "read and fitted");

    let (mut glyphs, mut hinted) = (0, 0);
    for fixture in inputs::cff_programs() {
        let Some(cff) = Cff::parse(&fixture.bytes) else {
            continue;
        };
        for glyph in 0..cff.glyph_count() {
            let glyph = u16::try_from(glyph).expect("a glyph index");
            glyphs += 1;
            hinted += usize::from(cff.declares_hints(glyph));
        }
    }
    assert!(
        hinted * 1000 < glyphs,
        "{hinted} of the committed programs' {glyphs} glyphs declare a stem"
    );
}

/// **The pages of mathematics are read** (FT-34.7): `inputs::formulas` writes
/// the same bytes every time, and each of its pages holds the two formulas of
/// each of its seven paragraphs, in the page's order, the one that begins the
/// paragraph in a line and the one under it displayed, each read as what the
/// generator places.
#[test]
fn the_pages_of_mathematics_hold_two_formulas_a_paragraph() {
    use tinker_pdf::{MathOptions, MathSource};

    let bytes = inputs::formulas(2);
    assert_eq!(bytes, inputs::formulas(2), "seeded");
    let doc = written_support::authored("two pages of mathematics", bytes);
    assert_eq!(doc.page_count(), 2);
    let inline = r"\( x_{i}^{2} \leq 1 \)";
    let displayed = [
        r"\[ x \leq \frac{a + \sqrt{b}}{2n} + \frac{1}{2} \sum\limits_{i = 1}^{n} \overline{xy} \in U \hat{y} \]",
        r"\[ x \leq \left( \begin{array}{cc} a & b + 1 \\ 12 & d_{i} \end{array} \right) + \left( {n \atop k} \right) \]",
    ];
    for page in doc.pages() {
        let zones = page.math(&MathOptions::default());
        let read: Vec<String> = zones
            .iter()
            .map(|zone| {
                assert_eq!(
                    (zone.source, &zone.warnings[..]),
                    (MathSource::Inferred, &[][..])
                );
                zone.latex().expect("a tree")
            })
            .collect();
        let known: Vec<&str> = (0..7).flat_map(|at| [inline, displayed[at % 2]]).collect();
        assert_eq!(read, known, "page {}", page.index());
    }
}

/// **The pages of text with its structure are read** (FT-25.11a): `inputs::chapters`
/// writes the same bytes every time, and each of its pages is exported as what the
/// generator draws, whether its tags say so or how it is drawn does: a heading, two
/// paragraphs, a list and a table, and neither its running head nor its number. Which
/// row heads the table is the tags' alone to say, since nothing drawn does.
#[test]
fn the_pages_of_text_export_alike_by_their_tags_and_by_how_they_are_drawn() {
    use tinker_pdf::export::ExportOptions;

    let exported = |tagged: bool| {
        let bytes = inputs::chapters(4, tagged);
        assert_eq!(bytes, inputs::chapters(4, tagged), "seeded");
        let doc = written_support::authored("four pages of text and its structure", bytes);
        let export = doc.export(&ExportOptions::default());
        assert!(export.warnings.is_empty(), "{:?}", export.warnings);
        export.markdown()
    };
    let tagged = exported(true);
    assert_eq!(tagged.replace("th>", "td>"), exported(false));
    assert!(!tagged.contains("Of words and of lines"), "{tagged}");
    let pages: Vec<&str> = tagged.split("<div id=").skip(1).collect();
    assert_eq!(pages.len(), 4, "{tagged}");
    for (at, page) in pages.into_iter().enumerate() {
        let number = at + 1;
        let blocks: Vec<&str> = page.trim_end().split("\n\n").collect();
        let [start, heading, first, second, list, table] = blocks[..] else {
            panic!("six blocks, not {blocks:#?}")
        };
        assert_eq!(start, format!("\"page-{number}\"></div>"));
        assert!(
            heading.starts_with(&format!("# On page {number}: ")),
            "{heading}"
        );
        assert!(first.starts_with("**Said first:** "), "{first}");
        assert!(second.len() > 200, "{second}");
        let items = list.lines().enumerate();
        let items = items.filter(|(at, item)| item.starts_with(&format!("{}. ", at + 1)));
        assert_eq!(items.count(), 3, "{list}");
        let head = "<table>\n<tr><th>Item</th><th>Units</th><th>Share</th></tr>\n";
        assert!(table.starts_with(head), "{table}");
        assert_eq!(table.matches("<tr><td>Item ").count(), 2, "{table}");
    }
}

/// How many of a render's pixels are inked — a channel under half — and how
/// many of those are a colour rather than a grey, their largest and smallest
/// channels a quarter of the range apart or more.
fn ink_and_colour(bitmap: &tinker_pdf::Bitmap) -> (usize, usize) {
    let n = bitmap.components();
    let pixels: Vec<&[u8]> = bitmap
        .data
        .chunks(bitmap.stride)
        .flat_map(|row| row.chunks(n).take(bitmap.width as usize))
        .collect();
    let inked = pixels
        .iter()
        .filter(|pixel| pixel[..3].iter().any(|&v| v < 128))
        .count();
    let coloured = pixels
        .iter()
        .filter(|pixel| {
            let most = pixel[..3].iter().max().copied().unwrap_or(0);
            let least = pixel[..3].iter().min().copied().unwrap_or(0);
            most - least >= 64
        })
        .count();
    (inked, coloured)
}

/// **The page of colour glyphs** (FT-06.17a) is what its two operations say
/// it is: the face is the same bytes every time and covers every capital the
/// lines set, 21 different ones a line and all 26 on the page, each a colour
/// glyph; the page `support/colour.rs` writes through the colour run writer
/// draws every glyph's graph, reopens to its lines' text and draws in colour
/// with no warning; and the same lines in the face's outlines, which the
/// planning baseline's arm writes in its place, read as the same text and
/// draw no colour.
#[test]
fn the_page_of_colour_glyphs_draws_its_lines_in_colour() {
    use tinker_pdf::colour_glyphs::ColourFace;
    use tinker_pdf::shaping::{write_run, Run};
    use tinker_pdf_cos::build::DocumentBuilder;
    use tinker_pdf_font::{PaletteChoice, Sfnt};
    use tinker_pdf_shape::bidi::BaseDirection;
    use tinker_pdf_shape::Shaper;

    let program = inputs::colour_face();
    assert_eq!(program, inputs::colour_face(), "by formula");
    let lines = inputs::colour_lines();
    assert_eq!(lines, inputs::colour_lines(), "by formula");
    assert_eq!(lines.len(), 25, "25 lines");
    for line in &lines {
        let mut capitals: Vec<char> = line.chars().collect();
        assert_eq!(capitals.len(), 21, "{line}: 21 glyphs");
        capitals.sort_unstable();
        capitals.dedup();
        assert_eq!(capitals.len(), 21, "{line}: 21 different capitals");
    }
    let face = Sfnt::parse(&program).expect("the face parses");
    for c in 'A'..='Z' {
        assert!(
            lines.iter().filter(|line| line.contains(c)).count() >= 20,
            "{c} stands on 20 lines or more"
        );
        assert!(
            face.glyph_for_char(c).is_some_and(|glyph| glyph != 0),
            "{c} is a glyph of the face"
        );
    }
    assert!(
        ColourFace::new(&face, PaletteChoice::Default).has_colour(),
        "the face carries colour glyphs"
    );

    // The head's page: `colour_page` holds every graph drawn.
    let in_colour = colour::colour_page(&program, &lines);
    colour::holds_its_lines(&in_colour, &lines);

    // The same lines in the face's outlines, as the planning baseline's arm
    // sets them, through the head's run writer with no colour face.
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_cid_font(b"F0", b"BenchColour", &program));
    let mut content = Vec::new();
    for (line, text) in lines.iter().enumerate() {
        let run = Run {
            font: b"F0",
            shaper: Shaper::new(&face),
            size: inputs::COLOUR_SIZE,
            matrix: inputs::colour_line_matrix(line),
            text,
            direction: BaseDirection::LeftToRight,
            colour: None,
        };
        assert!(write_run(&mut builder, &mut content, &run), "line {line}");
    }
    builder.add_page(595.0, 842.0, |page| page.raw(&content));
    let in_outlines = builder.finish();
    colour::holds_its_lines(&in_outlines, &lines);

    // Drawn with no warning, as the render group's setup holds its page.
    let drawn = |bytes: Vec<u8>| {
        let bitmap = tinker_pdf::Document::open(bytes)
            .expect("the page opens")
            .page(0)
            .expect("a page")
            .render(&RenderOptions::at_dpi(36.0));
        assert!(bitmap.warnings.is_empty(), "{:?}", bitmap.warnings);
        bitmap
    };
    let (inked, coloured) = ink_and_colour(&drawn(in_colour));
    assert!(
        inked > 0 && coloured * 4 > inked,
        "the colour glyphs are in colour: {coloured} of {inked} inked pixels"
    );
    let (inked, coloured) = ink_and_colour(&drawn(in_outlines));
    assert!(
        inked > 0 && coloured == 0,
        "the outlines are in the text's black: {coloured} of {inked} inked pixels coloured"
    );
}
