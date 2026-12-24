//! ED-36b: what becomes of the paths and of the text under a rectangle, by the mode that
//! is asked for.
//!
//! Each fixture draws a path that is known by a number no other has, so whether it is still
//! in the file is read out of the streams, and what is seen of the page is compared pixel by
//! pixel.

use tinker_pdf::redact::{
    LineArtMode, RedactionOptions, RedactionReport, RedactionWarning, Residue, TextMode,
};
use tinker_pdf::{Document, RenderOptions};

mod redact_support;
mod render_support;
mod written_support;
use redact_support::{differing, form, marked, redacted, sheet, streams, FIRST};
use render_support::{curvy_font_objects, raw_stream};

const AREA: [f64; 4] = [60.0, 60.0, 140.0, 140.0];

const MODES: [LineArtMode; 3] = [
    LineArtMode::Keep,
    LineArtMode::Covered,
    LineArtMode::Touched,
];

/// What the pages here name: a shading from one end of the page to the other, one that is
/// painted in a box under [`AREA`] and one in a box beside it.
const RESOURCES: &str = "/Resources << /Shading << \
     /All << /ShadingType 2 /ColorSpace /DeviceGray /Coords [0 0 200 0] /Function 5 0 R >> \
     /In << /ShadingType 2 /ColorSpace /DeviceGray /Coords [0 0 200 0] /Function 5 0 R \
     /BBox [70 70 130 130] >> \
     /Off << /ShadingType 2 /ColorSpace /DeviceGray /Coords [0 0 200 0] /Function 5 0 R \
     /BBox [150 150 190 190] >> >> \
     /ExtGState << /Wide << /LW 30 /LC 2 >> >> >>";

fn function() -> Vec<u8> {
    b"<< /FunctionType 2 /Domain [0 1] /C0 [0.2] /C1 [0.8] /N 1 >>".to_vec()
}

/// What draws a path, and whether that is left where a path the rectangle covers goes, and
/// where one that it touches does. An `@` is the number that it is known by.
type Case = (&'static str, bool, bool);

const CASES: &[Case] = &[
    // What is filled.
    ("70.@ 70 40 40 re f", false, false),
    ("60 60 80 80.@ re f", true, false),
    ("60 60 80 79.@ re f", false, false),
    ("100.@ 100 80 80 re f", true, false),
    ("150.@ 150 30 30 re f", true, true),
    ("70.@ 70 40 40 re 10 10 20 20 re f", true, false),
    // The ground of the page, and one with a hole where the rectangle is.
    ("0.@ 0 200 200 re f", true, false),
    ("20.@ 20 160 160 re 50 50 100 100 re f*", true, true),
    ("20.@ 20 160 160 re 50 50 100 100 re f", true, false),
    // A circle whose box is over the corner of the rectangle, and which is not.
    (
        "65.@ 40 m 65 53.8 53.8 65 40 65 c 26.2 65 15 53.8 15 40 c 15 26.2 26.2 15 40 15 c \
         53.8 15 65 26.2 65 40 c f",
        true,
        true,
    ),
    ("70.@ 70 m 130 70 100 130 v f", false, false),
    // What is stroked: a frame around the rectangle, one with a pen as wide as reaches it,
    // and lines through it, under it and up to it, where a cap tells.
    ("2 w 50.@ 50 100 100 re S", true, true),
    ("30 w 50.@ 50 100 100 re S", true, false),
    ("/Wide gs 50.@ 50 100 100 re S", true, false),
    ("10.@ 100 m 190 100 l S", true, false),
    ("70.@ 100 m 130 100 l S", false, false),
    ("8 w 20.@ 100 m 57 100 l S", true, true),
    ("8 w 2 J 20.@ 100 m 57 100 l S", true, false),
    ("8 w 1 J 100.@ 57 m 100 57 l S", true, false),
    // One that is filled and stroked is all of that.
    ("30 w 65.@ 65 60 60 re f", false, false),
    ("30 w 65.@ 65 60 60 re B", true, false),
    // Where the space is another as it goes.
    (
        "q 0.5 0 0 0.5 0 0 cm 150.@ 150 100 100 re f Q",
        false,
        false,
    ),
    ("q 2 0 0 2 0 0 cm 60.@ 60 20 20 re f Q", true, false),
    // One that paints nothing, of which nothing is seen beside the rectangle either.
    ("70.@ 70 40 40 re n", false, false),
    ("10.@ 10 180 180 re n", false, false),
    ("10.@ 10 20 20 re n", true, true),
    // What a clip lets be seen is under the rectangle, or beside it alone.
    ("q 70 70 40 40 re W n 0.@ 0 200 200 re f Q", false, false),
    ("q 10 10 30 30 re W n 0.@ 0 200 200 re f Q", true, false),
    (
        "q 70 70 40 40 re W n 10 10 30 30 re W n 70.@ 70 10 200 re f Q",
        true,
        false,
    ),
    // A shape that is a clip, of which nothing is seen beside the rectangle; one box says
    // nothing.
    (
        "q 70.@ 70 m 110 70 l 90 110 l h W n 0 0 200 200 re f Q",
        false,
        false,
    ),
    ("q 70.@ 70 m 110 70 l 90 110 l h W* f Q", false, false),
    ("q 70.@ 70 40 40 re W n 0 0 200 200 re f Q", true, true),
    (
        "q 100.@ 100 m 180 100 l 140 180 l h W n 0 0 200 200 re f Q",
        true,
        true,
    ),
    // One that is painted as well stays a clip.
    (
        "q 100.@ 100 m 180 100 l 140 180 l h W f 0 0 9 9 re f Q",
        true,
        true,
    ),
];

/// `cases` with a number of its own in the place of the `@` of each, which ends in no
/// zero: that is not written back.
fn numbered(cases: &[Case]) -> Vec<(String, String)> {
    let numbers = (31_007..).step_by(2);
    let numbered = cases.iter().zip(numbers).map(|((draws, ..), number)| {
        let number = number.to_string();
        (draws.replace('@', &number), number)
    });
    numbered.collect()
}

fn page(content: &str) -> Vec<u8> {
    sheet(content, RESOURCES, &[function()])
}

fn with(line_art: LineArtMode) -> RedactionOptions {
    RedactionOptions {
        line_art,
        ..RedactionOptions::default()
    }
}

/// The page redacted under [`AREA`].
#[track_caller]
fn cut(what: &str, file: &[u8], line_art: LineArtMode) -> (Document, RedactionReport) {
    redacted(what, file, &[AREA], &with(line_art))
}

/// Each mode leaves exactly the paths that it says it does, whichever stand beside them in
/// one stream, and what is seen beside the rectangle where no path is cut that is.
#[test]
fn each_line_art_mode_keeps_its_survivors() {
    let paths = numbered(CASES);
    let stays = |case: &Case, mode: LineArtMode| match mode {
        LineArtMode::Keep => true,
        LineArtMode::Covered => case.1,
        LineArtMode::Touched => case.2,
    };
    for (case, (draws, number)) in CASES.iter().zip(&paths) {
        let file = page(draws);
        let before = Document::open(file.clone()).expect("it opens");
        for mode in MODES {
            let named = format!("{draws} in {mode:?}");
            let (after, report) = cut(&named, &file, mode);
            let left = streams(&after);
            assert_eq!(left.contains(number), stays(case, mode), "{named}: {left}");
            assert_eq!(report.warnings, Vec::new(), "{named}");
            let (within, beside) = differing(&before, &after, AREA);
            if mode != LineArtMode::Touched {
                assert_eq!(beside, 0, "{named}");
            }
            if stays(case, mode) && mode == LineArtMode::Keep {
                assert_eq!((report.paths, report.paths_left, within), (0, 0, 0));
            }
        }
    }

    // All of them on one page.
    let content: Vec<String> = paths
        .iter()
        .map(|(draws, _)| format!("q {draws} Q"))
        .collect();
    let file = page(&content.join("\n"));
    for mode in MODES {
        let (after, _) = cut("all of them", &file, mode);
        let left = streams(&after);
        for (case, (draws, number)) in CASES.iter().zip(&paths) {
            let is_left = left.contains(number);
            assert_eq!(is_left, stays(case, mode), "{draws} in {mode:?}, among all");
        }
    }
}

/// What is counted is what went and what stayed under the rectangle.
#[test]
fn what_goes_and_what_stays_is_counted() {
    for (draws, mode, counts) in [
        ("70 70 9 9 re f 0 0 200 200 re f", LineArtMode::Keep, (0, 0)),
        (
            "70 70 9 9 re f 0 0 200 200 re f",
            LineArtMode::Covered,
            (1, 1),
        ),
        (
            "70 70 9 9 re f 0 0 200 200 re f",
            LineArtMode::Touched,
            (2, 0),
        ),
        // Nothing under it.
        ("0 0 9 9 re f 0 0 40 40 re S", LineArtMode::Touched, (0, 0)),
        // The clip and what is painted through it.
        (
            "70 70 m 110 70 l 90 110 l h W n 0 0 200 200 re f",
            LineArtMode::Covered,
            (2, 0),
        ),
    ] {
        let (_, report) = cut(draws, &page(draws), mode);
        assert_eq!(
            (report.paths, report.paths_left),
            counts,
            "{draws} {mode:?}"
        );
        let empty = redacted(draws, &page(draws), &[], &with(mode)).1;
        assert_eq!(empty, RedactionReport::default(), "{draws} {mode:?}");
    }
}

/// Rectangles cover together what none of them does alone, and a part between them that
/// none covers keeps the path.
#[test]
fn a_path_goes_where_the_rectangles_cover_it_together() {
    let file = page("20.31007 20 100 100 re f");
    let left = [10.0, 10.0, 70.0, 130.0];
    for (right, stays) in [
        ([70.0, 0.0, 150.0, 125.0], false),
        ([60.0, 0.0, 150.0, 125.0], false),
        ([72.0, 0.0, 150.0, 125.0], true),
        ([70.0, 0.0, 150.0, 110.0], true),
    ] {
        let options = with(LineArtMode::Covered);
        let (after, report) = redacted("two of them", &file, &[left, right], &options);
        assert_eq!(streams(&after).contains("31007"), stays, "{right:?}");
        assert_eq!(
            (report.paths, report.paths_left),
            (usize::from(!stays), usize::from(stays))
        );
    }
}

/// A shading that `sh` paints is all that its clip and its own box let be seen, and goes or
/// stays as a path does that is as large.
#[test]
fn a_shading_goes_as_what_is_seen_of_it() {
    for (draws, covered, touched) in [
        ("/All sh", true, false),
        ("/In sh", false, false),
        ("/Off sh", true, true),
        ("q 70 70 40 40 re W n /All sh Q", false, false),
        ("q 70 70 40 40 re W n /Off sh Q", true, true),
        ("q 0 0 40 40 re W n /All sh Q", true, true),
        ("q 70 70 m 110 70 l 90 110 l h W n /All sh Q", false, false),
    ] {
        let file = page(draws);
        let before = Document::open(file.clone()).expect("it opens");
        for (mode, stays) in MODES.into_iter().zip([true, covered, touched]) {
            let named = format!("{draws} in {mode:?}");
            let (after, _) = cut(&named, &file, mode);
            assert_eq!(streams(&after).contains(" sh"), stays, "{named}");
            let (within, beside) = differing(&before, &after, AREA);
            assert_eq!(within > 0, !stays, "{named}: what went was seen");
            // The renderer has a shading past its own box.
            let is_boxed = draws.contains("/In") || draws.contains("/Off");
            let is_as_it_was = beside == 0 || is_boxed || mode == LineArtMode::Touched;
            assert!(is_as_it_was, "{named}");
        }
    }
}

/// The paths of a form are judged at each place that draws it, and those of an appearance
/// where it is shown: a copy without them where they go, and the form as it was where not.
#[test]
fn the_paths_of_a_form_are_judged_where_it_is_drawn() {
    let resources = "/Resources << /XObject << /Fm 5 0 R >> >>";
    let shape = form("70.31007 70 40 40 re f", "");
    let twice = "q /Fm Do Q q 1 0 0 1 -65 -65 cm /Fm Do Q";
    let shown = "/Annots [6 0 R]";
    let annotation = |rect: &str| {
        format!(
            "<< /Type /Annot /Subtype /Stamp /F 4 /Rect [{rect}] \
             /AP << /N 5 0 R >> >>"
        )
        .into_bytes()
    };
    // Whether one that is covered is still in the file, and whether one is seen elsewhere.
    for (what, content, entries, more, stays) in [
        ("once", "/Fm Do", resources, None, false),
        ("twice", twice, resources, None, true),
        ("under", "", shown, Some(annotation("0 0 200 200")), false),
        ("beside", "", shown, Some(annotation("0 0 50 50")), true),
    ] {
        let mut objects = vec![shape.clone()];
        objects.extend(more);
        let file = sheet(content, entries, &objects);
        let before = Document::open(file.clone()).expect("it opens");
        for mode in [LineArtMode::Covered, LineArtMode::Touched] {
            let (after, report) = cut(what, &file, mode);
            assert_eq!(streams(&after).contains("31007"), stays, "{what}");
            assert_eq!(report.paths, usize::from(what != "beside"), "{what}");
            let (within, beside) = differing(&before, &after, AREA);
            assert_eq!((within > 0, beside), (what != "beside", 0), "{what}");
        }
    }
}

/// A form is judged in the state that draws it: with the pen and through the clip that are
/// in force there, and with those that it sets itself instead.
#[test]
fn the_paths_of_a_form_are_judged_in_the_state_it_is_drawn_in() {
    let resources = "/Resources << /XObject << /Fm 5 0 R >> >>";
    let frame = "50.31007 50 100 100 re S";
    let set = "2 w 50.31007 50 100 100 re S";
    let ground = "0.31007 0 200 200 re f";
    // What sets the state, what the form draws, and whether it is left in each mode.
    for (state, draws, covered, touched) in [
        ("30 w", frame, true, false),
        ("2 w", frame, true, true),
        ("30 w", set, true, true),
        ("70 70 40 40 re W n", ground, false, false),
        ("", ground, true, false),
        // Both: a form that is drawn in one place in two states is judged in each.
        ("q 30 w /Fm Do Q 2 w", frame, true, true),
        ("q 70 70 40 40 re W n /Fm Do Q", ground, true, false),
    ] {
        let file = sheet(&format!("{state} /Fm Do"), resources, &[form(draws, "")]);
        for (mode, stays) in MODES.into_iter().zip([true, covered, touched]) {
            let named = format!("{state} and {draws} in {mode:?}");
            let (after, report) = cut(&named, &file, mode);
            assert_eq!(streams(&after).contains("31007"), stays, "{named}");
            assert_eq!(report.warnings, Vec::new(), "{named}");
        }
    }
}

/// What stands beside the rectangle is painted through a soft mask as well, and with a
/// pattern: a path of the mask's group goes where it is covered and stays where it is only
/// touched, and one of a pattern's cell stays, the path that is painted with it being the
/// one that is judged.
#[test]
fn a_mask_and_a_pattern_keep_what_shows_beside_the_rectangle() {
    let group = |draws: &str| {
        form(
            draws,
            "/Group << /S /Transparency /CS /DeviceGray >> /Resources << >>",
        )
    };
    let masked = "/Resources << /ExtGState << /Gs << /SMask << /S /Luminosity /G 5 0 R >> >> >> >>";
    let content = "/Gs gs 150.31008 150 40 40 re f";
    for (draws, stays) in [
        ("1 g 0.31007 0 200 200 re f", true),
        ("1 g 70.31007 70 40 40 re f 0 0 200 200 re f", false),
    ] {
        let file = sheet(content, masked, &[group(draws)]);
        let before = Document::open(file.clone()).expect("it opens");
        let (after, _) = cut(draws, &file, LineArtMode::Touched);
        assert_eq!(streams(&after).contains("31007"), stays, "{draws}");
        assert_eq!(differing(&before, &after, AREA), (0, 0), "{draws}");
    }

    let cell = raw_stream(
        "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 20 20] \
         /XStep 20 /YStep 20 /Resources << >>",
        b"5.31007 5 10 10 re f",
    );
    let patterned = "/Resources << /Pattern << /Pt 5 0 R >> >>";
    let content = "/Pattern cs /Pt scn 80.31008 80 40 40 re f 10.31009 10 180 20 re f";
    let file = sheet(content, patterned, &[cell]);
    let before = Document::open(file.clone()).expect("it opens");
    for mode in [LineArtMode::Covered, LineArtMode::Touched] {
        let (after, _) = cut("a pattern", &file, mode);
        let left = streams(&after);
        let is_left = ["31007", "31008", "31009"].map(|number| left.contains(number));
        assert_eq!(is_left, [true, false, true]);
        let (within, beside) = differing(&before, &after, AREA);
        assert!(within > 0 && beside == 0);
    }
}

/// The icon of a note is as large on the screen however far the page is zoomed. Its text and
/// its images are cut where any zoom shows them under the rectangle; its paths where the
/// page as it is does, so that a note that hangs above the rectangle and to the left of it
/// keeps its icon in every mode. One that is under the rectangle goes with all that it is,
/// and is asked to stay here.
#[test]
fn the_icon_of_a_note_is_judged_at_its_own_size() {
    let icon = form("20.31007 20 160 160 re f", "");
    let note = |rect: &str| {
        format!(
            "<< /Type /Annot /Subtype /Text /F 28 /Contents (a note) /Rect [{rect}] \
             /AP << /N 5 0 R >> >>"
        )
    };
    let over = |x: u32, y: u32| note(&format!("{x} {y} {} {}", x + 20, y + 20));
    for (what, note, covered, touched) in [
        ("above and to the left", over(10, 160), true, true),
        ("under it", over(90, 90), false, false),
        ("at its side", over(130, 90), true, false),
    ] {
        let file = sheet("", "/Annots [6 0 R]", &[icon.clone(), note.into_bytes()]);
        let before = Document::open(file.clone()).expect("it opens");
        for (mode, stays) in MODES.into_iter().zip([true, covered, touched]) {
            let named = format!("{what} in {mode:?}");
            let options = RedactionOptions {
                leave: Residue {
                    annotations: true,
                    ..Residue::NONE
                },
                ..with(mode)
            };
            let (after, report) = redacted(&named, &file, &[AREA], &options);
            assert_eq!(streams(&after).contains("31007"), stays, "{named}");
            assert_eq!(report.paths, usize::from(!stays), "{named}");
            let (within, beside) = differing(&before, &after, AREA);
            assert_eq!(within + beside > 0, !stays, "{named}");
        }
    }
}

/// Text that is kept is kept wherever the page draws it, and reads as it did under the
/// marks: in the page, in a form, in a cell and in an appearance. What else is under the
/// rectangle goes as its own mode has it, and no run is said to be left that was asked to
/// be.
#[test]
fn text_none_marks_only() {
    let fonts = "/Resources << /Font << /F0 5 0 R >> >>";
    let words = |words: &str| format!("BT /F0 10 Tf 62 100 Td ({words}) Tj ET");
    let cell = raw_stream(
        &format!(
            "/Type /Pattern /PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 200 200] \
             /XStep 200 /YStep 200 {fonts}"
        ),
        words("tiled").as_bytes(),
    );
    let mut objects = curvy_font_objects();
    objects.extend([
        form(&words("formed"), fonts),
        cell,
        b"<< /Type /Annot /Subtype /Stamp /F 4 /Rect [0 0 200 200] /AP << /N 11 0 R >> >>".to_vec(),
        form(&words("stamped"), fonts),
    ]);
    let content = format!(
        "{} /Fm Do /Pattern cs /Pt scn 0 0 200 200 re f 0 g 70.31007 70 20 20 re f \
         BT /None 10 Tf 70 80 Td (unknown) Tj ET",
        words("said")
    );
    let entries = "/Annots [10 0 R] /Resources << /Font << /F0 5 0 R >> /XObject << /Fm 8 0 R >> \
         /Pattern << /Pt 9 0 R >> >>";
    let file = sheet(&content, entries, &objects);
    let before = Document::open(file.clone()).expect("it opens");
    let text = |document: &Document| {
        let page = document.page(0).expect("a page");
        page.text().plain_text()
    };
    assert!(text(&before).contains("said") && text(&before).contains("formed"));

    let every = ["(said)", "(formed)", "(tiled)", "(stamped)", "(unknown)"];
    for (mode, left) in [
        (TextMode::Keep, &every[..]),
        (TextMode::Remove, &every[4..]),
    ] {
        let options = RedactionOptions {
            text: mode,
            ..RedactionOptions::default()
        };
        let (after, report) = marked("text that is kept", &file, &[AREA], &options);
        let streams = streams(&after);
        let is_left: Vec<&str> = every
            .into_iter()
            .filter(|word| streams.contains(word))
            .collect();
        assert_eq!(is_left, left, "{mode:?}");
        assert!(!streams.contains("31007"), "the path goes in either");
        assert_eq!(report.paths, 1, "{mode:?}");
        let page = after.page(0).expect("a page");
        let marked = page.render(&RenderOptions::default());
        for y in 60..140 {
            let row = &marked.data[y * marked.stride..];
            let covered = &row[60 * marked.components()..140 * marked.components()];
            let is_black = covered
                .chunks(marked.components())
                .all(|pixel| pixel[..3] == [0, 0, 0]);
            assert!(is_black, "{mode:?}: row {y}");
        }
        if mode == TextMode::Keep {
            assert_eq!(text(&after), text(&before));
            assert_eq!((report.operations, report.glyphs), (0, 0));
            assert_eq!(report.warnings, Vec::new());
        }
    }
}

/// Words in a mode that clips (9.3.6) let what is painted after them be seen through them
/// alone. Where all of a text object go, nothing is seen of it; where some stay, it is seen
/// through those; and what was no clip is none, nor one that a `Q` has ended.
#[test]
fn a_clip_of_words_that_went_lets_nothing_be_seen() {
    let fonts = "/Resources << /Font << /F0 5 0 R >> >>";
    let entries = "/Resources << /Font << /F0 5 0 R >> /XObject << /Fm 8 0 R >> >>";
    let fill = "0 0 200 200 re f";
    let words = |x: u32, words: &str| format!("BT /F0 30 Tf {x} 80 Td ({words}) Tj ET");
    let seen = |content: &str, of_form: &str| {
        let mut objects = curvy_font_objects();
        objects.push(form(of_form, fonts));
        let file = sheet(content, entries, &objects);
        let what = format!("{content} | {of_form}");
        let (after, report) = redacted(&what, &file, &[AREA], &with(LineArtMode::Keep));
        assert_eq!(report.warnings, Vec::new(), "{what}");
        let empty = Document::open(sheet("", "", &[])).expect("it opens");
        let (within, beside) = differing(&after, &empty, AREA);
        (within > 0, beside > 0)
    };
    // The first two letters are under the rectangle, and what is after them is not.
    let gone = words(110, "AB");
    let left = words(110, "ABC");
    let blank = words(110, "AB ");
    let nothing = (false, false);
    for (content, expected) in [
        (format!("7 Tr {gone} {fill}"), nothing),
        (format!("4 Tr {gone} {fill}"), nothing),
        (format!("7 Tr {left} {fill}"), (false, true)),
        (format!("7 Tr {blank} {fill}"), nothing),
        (format!("{gone} {fill}"), (true, true)),
        (format!("7 Tr 0 Tr {gone} {fill}"), (true, true)),
        (format!("q 7 Tr {gone} Q {fill}"), (true, true)),
        (format!("q 7 Tr Q {gone} {fill}"), (true, true)),
        // Nothing went, and no more is seen for it than was.
        (format!("7 Tr BT ET {fill}"), (true, true)),
        (format!("7 Tr {} {fill}", words(150, "A")), (false, true)),
        // A path that begins before the words and is painted after them.
        (format!("7 Tr 0 0 m 200 0 l 200 200 l {gone} f"), nothing),
    ] {
        assert_eq!(seen(&content, ""), expected, "{content}");
        assert_eq!(seen("/Fm Do", &content), expected, "{content} in a form");
    }
    // Words that no `BT` is before are a clip from an `ET` of the page on, and one of a form
    // ends nothing.
    let loose = format!("7 Tr /F0 30 Tf 1 0 0 1 110 80 Tm (AB) Tj ET {fill}");
    assert_eq!(seen(&loose, ""), nothing);
    assert_eq!(seen("/Fm Do", &loose), (true, true));
    // A form is told apart by the mode that it is drawn in.
    let of_form = format!("{gone} {fill}");
    let (clip, plain) = ("q 7 Tr /Fm Do Q", "q /Fm Do Q");
    for (content, expected) in [
        (clip.to_string(), nothing),
        (format!("{clip} {clip}"), nothing),
        (format!("{clip} {plain}"), (true, true)),
        (format!("{plain} {clip}"), (true, true)),
    ] {
        assert_eq!(seen(&content, &of_form), expected, "{content}");
    }
}

/// A path that nothing begins is nowhere, and one that goes too far off to be told from
/// another is anywhere: each goes and is named, but where every path stays.
#[test]
fn a_path_that_cannot_be_measured_goes_and_is_named() {
    let far = format!("0 0 m 1{} 5.31007 l S", "0".repeat(80));
    for draws in ["5.31007 5 l 9 9 l S", far.as_str(), "5.31007 5 l 9 9 l W n"] {
        for mode in MODES {
            let (after, report) = cut(draws, &page(draws), mode);
            let stays = mode == LineArtMode::Keep;
            assert_eq!(streams(&after).contains("31007"), stays, "{draws}");
            let named = RedactionWarning::UnmeasuredPaths { paths: 1 };
            let warnings = if stays { Vec::new() } else { vec![named] };
            assert_eq!(report.warnings, warnings, "{draws} in {mode:?}");
        }
    }
    assert_eq!(FIRST, 5, "what the fixtures name");
}
