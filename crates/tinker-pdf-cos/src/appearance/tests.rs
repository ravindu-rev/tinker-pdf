use super::paint::number;
use std::ops::Range;

use super::text::{default_appearance, line_end, paragraphs, wrap, Measure, Opportunities};
use super::*;
use crate::build::DocumentBuilder;
use crate::edit::annot::{self, Color};

fn doc() -> CosDocument {
    let mut builder = DocumentBuilder::new();
    builder.add_page(200.0, 200.0, |_| {});
    crate::written_support::authored("a blank page", builder.finish())
}

fn text_of(stream: &StreamData) -> String {
    String::from_utf8_lossy(&stream.data).into_owned()
}

/// The form [`synthesize`] draws `annotation` with, which brings nothing with it.
fn form_of(doc: &CosDocument, annotation: &Dict) -> Option<StreamData> {
    let drawn = synthesize(doc, annotation)?;
    assert!(drawn.objects.is_empty(), "{} objects", drawn.objects.len());
    Some(drawn.form)
}

const RED: Color = Color {
    r: 1.0,
    g: 0.0,
    b: 0.0,
};

fn rect() -> Rect {
    Rect {
        x0: 10.0,
        y0: 20.0,
        x1: 110.0,
        y1: 60.0,
    }
}

#[test]
fn a_highlight_multiplies_so_the_text_shows_through() {
    let doc = doc();
    let quad = [10.0, 60.0, 110.0, 60.0, 10.0, 20.0, 110.0, 20.0];
    let dict = annot::highlight(&doc, &[quad], RED);
    let stream = form_of(&doc, &dict).expect("a highlight has an appearance");

    let content = text_of(&stream);
    assert!(content.contains("/GS0 gs"), "the blend state is selected");
    assert!(content.contains("1 0 0 rg"), "in the annotation's colour");
    assert!(content.ends_with("f\n"), "and the quads are filled");

    let resources = stream
        .dict
        .get_dict(doc.intern(b"Resources"))
        .expect("resources");
    let states = resources
        .get_dict(doc.intern(b"ExtGState"))
        .and_then(|d| d.get_dict(doc.intern(b"GS0")))
        .expect("the state is defined, not merely named");
    assert_eq!(
        states.get_name(doc.intern(b"BM")),
        Some(doc.intern(b"Multiply"))
    );
}

/// An annotation that names the blend mode it is painted in is painted in it by
/// whoever draws the appearance (ISO 32000-2 12.5.5), so its highlight does not blend
/// by itself; no `/BM`, `Normal` and what is no mode leave it to.
#[test]
fn a_highlight_leaves_the_mode_its_annotation_names_to_the_page() {
    let doc = doc();
    let state = |entries: &str| {
        let highlight = format!(
            "<< /Subtype /Highlight /Rect [0 0 100 100] /C [1 0 0] \
             /QuadPoints [10 60 90 60 10 40 90 40] {entries} >>"
        );
        let look = form_of(&doc, &parsed(&doc, &highlight)).expect("an appearance");
        let state = look
            .dict
            .get_dict(doc.intern(b"Resources"))
            .and_then(|r| r.get_dict(doc.intern(b"ExtGState")))
            .and_then(|s| s.get_dict(doc.intern(b"GS0")))
            .cloned();
        let selected = text_of(&look).matches("/GS0 gs\n").count();
        assert_eq!(selected, usize::from(state.is_some()), "{entries}");
        state
    };
    let blend = |state: Option<Dict>| state.and_then(|s| s.get_name(doc.intern(b"BM")));
    let multiply = Some(doc.intern(b"Multiply"));

    for mode in [
        "",
        "/BM /Normal",
        "/BM /Compatible",
        "/BM /Sideways",
        "/BM 7",
    ] {
        assert_eq!(blend(state(mode)), multiply, "{mode}");
    }
    for mode in ["/BM /Multiply", "/BM /Darken", "/BM /Luminosity"] {
        assert_eq!(state(mode), None, "{mode}");
        let half = state(&format!("{mode} /CA 0.5")).expect("a state for its opacity");
        assert_eq!(half.get_number(doc.intern(b"ca")), Some(0.5));
        assert_eq!(blend(Some(half)), None, "{mode}");
    }
}

/// The corner order of `/QuadPoints` is the classic trap: taken in
/// sequence it draws a bow tie rather than a rectangle.
#[test]
fn a_highlight_quad_is_not_drawn_bow_tied() {
    let doc = doc();
    let quad = [10.0, 60.0, 110.0, 60.0, 10.0, 20.0, 110.0, 20.0];
    let dict = annot::highlight(&doc, &[quad], RED);
    let content = text_of(&form_of(&doc, &dict).expect("an appearance"));

    // Upper-left, upper-right, lower-right, lower-left: the second point
    // shares the first's y, and the third shares the fourth's.
    let path: Vec<&str> = content
        .lines()
        .filter(|l| l.ends_with(" m") || l.ends_with(" l"))
        .collect();
    assert_eq!(
        path,
        vec!["10 60 m", "110 60 l", "110 20 l", "10 20 l"],
        "the corners are reordered into a path"
    );
}

/// A quad marks the same text whichever order its corners are in: by rows, as
/// nearly every producer writes them, counter-clockwise from the foot of the
/// text, as 12.5.6.10 says, or clockwise from its head. Level, turned and
/// upright text, under each of the four markups.
#[test]
fn a_quad_is_read_in_the_standards_order_too() {
    let doc = doc();
    // The upper left, upper right, lower left and lower right corners.
    let quads = [
        [10.0, 60.0, 110.0, 60.0, 10.0, 20.0, 110.0, 20.0],
        [20.0, 40.0, 100.0, 100.0, 35.0, 20.0, 115.0, 80.0],
        [40.0, 10.0, 40.0, 90.0, 60.0, 10.0, 60.0, 90.0],
    ];
    for quad in quads {
        let [ulx, uly, urx, ury, llx, lly, lrx, lry] = quad;
        for subtype in ["Highlight", "Underline", "StrikeOut", "Squiggly"] {
            let drawn = |corners: [f64; 8]| {
                let corners = corners.map(|v| v.to_string()).join(" ");
                content_of(
                    &doc,
                    &format!(
                        "<< /Subtype /{subtype} /Rect [0 0 200 200] /QuadPoints [{corners}] >>"
                    ),
                )
                .expect("a markup draws")
            };
            let by_rows = drawn(quad);
            assert_eq!(
                drawn([llx, lly, lrx, lry, urx, ury, ulx, uly]),
                by_rows,
                "{subtype} over {quad:?}, counter-clockwise from its foot"
            );
            assert_eq!(
                drawn([ulx, uly, urx, ury, lrx, lry, llx, lly]),
                by_rows,
                "{subtype} over {quad:?}, clockwise from its head"
            );
        }
    }
}

#[test]
fn a_form_maps_onto_its_rectangle_without_a_transform() {
    let doc = doc();
    let dict = annot::square(&doc, rect(), RED, 2.0);
    let stream = form_of(&doc, &dict).expect("an appearance");

    let bbox = stream
        .dict
        .get_array(doc.intern(b"BBox"))
        .expect("a bounding box");
    let values: Vec<f64> = bbox.iter().filter_map(Object::as_number).collect();
    assert_eq!(
        values,
        vec![10.0, 20.0, 110.0, 60.0],
        "the box equals /Rect, so 12.5.5's mapping is the identity"
    );

    let matrix = stream
        .dict
        .get_array(doc.intern(b"Matrix"))
        .expect("a matrix");
    let values: Vec<f64> = matrix.iter().filter_map(Object::as_number).collect();
    assert_eq!(values, vec![1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
}

/// A stroke is centred on its path, so a border drawn on the rectangle
/// itself loses its outer half to the bounding box.
#[test]
fn a_border_is_inset_by_half_its_width() {
    let doc = doc();
    let dict = annot::square(&doc, rect(), RED, 4.0);
    let content = text_of(&form_of(&doc, &dict).expect("an appearance"));
    assert!(
        content.contains("12 22 96 36 re"),
        "inset by two on every side, got: {content}"
    );
}

#[test]
fn a_square_with_no_colour_at_all_has_no_appearance() {
    let doc = doc();
    let mut dict = annot::square(&doc, rect(), RED, 1.0);
    dict.insert(doc.intern(b"C"), Object::Array(Vec::new()));
    assert!(
        form_of(&doc, &dict).is_none(),
        "an empty /C means transparent, and nothing to draw"
    );
}

#[test]
fn a_link_gets_no_appearance() {
    let doc = doc();
    let page = crate::pages::collect(&doc)[0].reference;
    let dict = annot::link(&doc, rect(), page);
    assert!(form_of(&doc, &dict).is_none());
}

#[test]
fn a_sticky_note_draws_something() {
    let doc = doc();
    let dict = annot::text_note(&doc, rect(), "hello", true);
    let content = text_of(&form_of(&doc, &dict).expect("an appearance"));
    assert!(content.contains(" re"), "a note body");
    assert!(content.contains("B\n"), "filled and stroked");
}

#[test]
fn a_degenerate_rectangle_has_no_appearance() {
    let doc = doc();
    let flat = Rect {
        x0: 10.0,
        y0: 20.0,
        x1: 10.0,
        y1: 20.0,
    };
    let dict = annot::square(&doc, flat, RED, 1.0);
    assert!(form_of(&doc, &dict).is_none());
}

#[test]
fn an_unknown_subtype_is_left_alone() {
    let doc = doc();
    let mut dict = annot::square(&doc, rect(), RED, 1.0);
    // No table of 12.5.6 has such a one.
    dict.insert(
        doc.intern(b"Subtype"),
        Object::Name(doc.intern(b"Trapezium")),
    );
    assert!(
        form_of(&doc, &dict).is_none(),
        "better no appearance than a wrong one"
    );
}

#[test]
fn cmyk_and_grey_colours_are_converted() {
    let doc = doc();
    let mut dict = annot::square(&doc, rect(), RED, 1.0);

    dict.insert(doc.intern(b"C"), Object::Array(vec![Object::Real(0.5)]));
    let grey = text_of(&form_of(&doc, &dict).expect("an appearance"));
    assert!(grey.contains("0.5 0.5 0.5 RG"), "grey replicates");

    dict.insert(
        doc.intern(b"C"),
        Object::Array(vec![
            Object::Real(0.0),
            Object::Real(1.0),
            Object::Real(1.0),
            Object::Real(0.0),
        ]),
    );
    let cmyk = text_of(&form_of(&doc, &dict).expect("an appearance"));
    assert!(cmyk.contains("1 0 0 RG"), "cmyk red, got: {cmyk}");
}

#[test]
fn numbers_never_come_out_in_exponential_notation() {
    let mut out = Vec::new();
    number(&mut out, 0.000_012_5);
    number(&mut out, f64::INFINITY);
    number(&mut out, f64::NAN);
    let text = String::from_utf8(out).expect("ascii");
    assert!(
        !text.contains('e') && !text.contains("inf") && !text.contains("NaN"),
        "no tokenizer accepts those, got: {text}"
    );
    // A whole number past a 32-bit integer is a real token, which this
    // crate's lexer reads without clamping it.
    for (value, written) in [(2_147_483_647.0, "2147483647"), (4e9, "4000000000.0")] {
        let mut out = Vec::new();
        number(&mut out, value);
        assert_eq!(String::from_utf8_lossy(&out), written);
    }
    let mut huge = Vec::new();
    number(&mut huge, -1e300);
    assert!(lexes_cleanly(&huge), "{}", String::from_utf8_lossy(&huge));
}

/// A stream as the writer would emit it: the dictionary, then the
/// content, so a change to either is a change to the pinned text.
fn written(doc: &CosDocument, stream: Option<StreamData>) -> String {
    let Some(stream) = stream else {
        return "none".to_owned();
    };
    let mut out = Vec::new();
    crate::write::write_object(&mut out, &Object::Dict(stream.dict), doc.names_table());
    out.extend_from_slice(b"\n--\n");
    out.extend_from_slice(&stream.data);
    String::from_utf8_lossy(&out).into_owned()
}

fn with_subtype(doc: &CosDocument, mut dict: Dict, subtype: &[u8]) -> Dict {
    dict.insert(doc.intern(b"Subtype"), Object::Name(doc.intern(subtype)));
    dict
}

/// The seven subtypes this module drew before it drew any other, byte
/// for byte, as the editor's own constructors (and those constructors
/// with the subtype changed, for the three that have none) ask for them.
///
/// Every subtype added since is added beside these, and none of them may
/// move a byte here: an annotation a caller wrote yesterday must get the
/// same appearance today. A key one of these seven did not read — `/CA`,
/// a dash, `/RD` — may change what it draws *when it is present*, and
/// none of these dictionaries carries one.
#[test]
fn the_seven_first_subtypes_are_drawn_exactly_as_they_were() {
    let doc = doc();
    let quad = [10.0, 60.0, 110.0, 60.0, 10.0, 20.0, 110.0, 20.0];
    let page = crate::pages::collect(&doc)[0].reference;
    let mut circle = with_subtype(&doc, annot::square(&doc, rect(), RED, 2.0), b"Circle");
    circle.insert(
        doc.intern(b"IC"),
        Object::Array(vec![
            Object::Real(0.0),
            Object::Real(0.0),
            Object::Real(1.0),
        ]),
    );
    let no_resources = "<</Type /XObject/Subtype /Form/BBox [10 20 110 60]\
/Matrix [1 0 0 1 0 0]/Resources <<>>>>\n--\n";
    let cases: [(&str, Dict, String); 7] = [
        (
            "Highlight",
            annot::highlight(&doc, &[quad], RED),
            "<</Type /XObject/Subtype /Form/BBox [10 20 110 60]/Matrix [1 0 0 1 0 0]\
/Resources <</ExtGState <</GS0 <</Type /ExtGState/BM /Multiply>>>>>>>>\n--\n\
/GS0 gs\n1 0 0 rg\n10 60 m\n110 60 l\n110 20 l\n10 20 l\nh\nf\n"
                .to_owned(),
        ),
        (
            "Underline",
            with_subtype(&doc, annot::highlight(&doc, &[quad], RED), b"Underline"),
            format!("{no_resources}1 0 0 RG\n2.8 w\n10 22.4 m\n110 22.4 l\nS\n"),
        ),
        (
            "StrikeOut",
            with_subtype(&doc, annot::highlight(&doc, &[quad], RED), b"StrikeOut"),
            format!("{no_resources}1 0 0 RG\n2.8 w\n10 36.8 m\n110 36.8 l\nS\n"),
        ),
        (
            "Square",
            annot::square(&doc, rect(), RED, 2.0),
            format!("{no_resources}1 0 0 RG\n2 w\n11 21 98 38 re\nS\n"),
        ),
        (
            "Circle",
            circle,
            format!(
                "{no_resources}0 0 1 rg\n1 0 0 RG\n2 w\n11 40 m\n\
11 50.4934 32.938 59 60 59 c\n87.062 59 109 50.4934 109 40 c\n\
109 29.5066 87.062 21 60 21 c\n32.938 21 11 29.5066 11 40 c\nh\nB\n"
            ),
        ),
        (
            "Text",
            annot::text_note(&doc, rect(), "hello", true),
            format!(
                "{no_resources}1 0.82 0 rg\n0 0 0 RG\n1.5 w\n11 21 98 38 re\nB\n\
30.6 34.3 m\n89.4 34.3 l\n30.6 43.8 m\n89.4 43.8 l\nS\n"
            ),
        ),
        ("Link", annot::link(&doc, rect(), page), "none".to_owned()),
    ];
    for (subtype, dict, expected) in cases {
        assert_eq!(
            written(&doc, form_of(&doc, &dict)),
            expected,
            "/{subtype}'s appearance moved"
        );
    }
}

/// The pin above holds for the dictionaries the editor's constructors
/// make, which carry none of the entries the first seven did not read
/// before; with one, they draw what it says — an underline under `/CA`
/// selects a state first. And a malformed entry declines them as it
/// declines the rest, whether they read it before or not: `/QuadPoints`
/// that are not whole quads of numbers, a colour of two components, a
/// negative width, a `/Border` that is not three numbers.
#[test]
fn the_first_seven_draw_what_an_entry_they_did_not_read_says() {
    let doc = doc();
    let underline =
        "<< /Subtype /Underline /Rect [0 0 100 100] /QuadPoints [10 80 90 80 10 20 90 20]";
    assert_eq!(
        content_of(&doc, &format!("{underline} >>")).as_deref(),
        Some("0 0 0 RG\n4.2 w\n10 23.6 m\n90 23.6 l\nS\n")
    );
    assert_eq!(
        content_of(&doc, &format!("{underline} /CA 0.5 >>")).as_deref(),
        Some("/GS0 gs\n0 0 0 RG\n4.2 w\n10 23.6 m\n90 23.6 l\nS\n")
    );
    for declined in [
        "<< /Subtype /Underline /Rect [0 0 100 100] \
         /QuadPoints [10 80 90 80 10 20 90 (x) 20] >>",
        "<< /Subtype /Highlight /Rect [0 0 100 100] \
         /QuadPoints [10 80 90 80 10 20 90 20 5] >>",
        "<< /Subtype /StrikeOut /Rect [0 0 100 100] \
         /QuadPoints [10 80 90 80 10 20 90 20] /C [1 0] >>",
        "<< /Subtype /Square /Rect [10 20 110 60] /C [1 0 0] /BS << /W -2 >> >>",
        "<< /Subtype /Square /Rect [10 20 110 60] /C [1 0 0] /Border [0 0 (x)] >>",
        "<< /Subtype /Square /Rect [10 20 110 60] /C [1 0 0] /Border [0 0] >>",
        "<< /Subtype /Circle /Rect [10 20 110 60] /C [1 0 0] /IC [0 0 1 (x)] >>",
        "<< /Subtype /Text /Rect [10 20 110 60] /C (red) >>",
        "<< /Subtype /Text /Rect [10 20 110 400000000000000000000000000000000000000.0] >>",
    ] {
        assert_eq!(content_of(&doc, declined), None, "{declined}");
    }
}

/// 12.5.6.10: an underline is under the text it marks and a strike-out through it,
/// whichever way that runs. The quads are of text forty units high that runs up the
/// page, down it and upside down across it, and of one ten high along a slope of three
/// in four.
#[test]
fn an_underline_runs_along_turned_text() {
    let doc = doc();
    let line = |subtype: &str, quad: &str| {
        let text = format!("<< /Subtype /{subtype} /Rect [0 0 100 100] /QuadPoints [{quad}] >>");
        content_of(&doc, &text).expect("a line")
    };
    let drawn =
        |width: &str, from: &str, to: &str| format!("0 0 0 RG\n{width} w\n{from} m\n{to} l\nS\n");
    for (quad, under, through) in [
        (
            "20 10 20 90 60 10 60 90",
            ("57.6 10", "57.6 90"),
            ("43.2 10", "43.2 90"),
        ),
        (
            "60 90 60 10 20 90 20 10",
            ("22.4 90", "22.4 10"),
            ("36.8 90", "36.8 10"),
        ),
        (
            "90 20 10 20 90 60 10 60",
            ("90 57.6", "10 57.6"),
            ("90 43.2", "10 43.2"),
        ),
    ] {
        let underline = line("Underline", quad);
        assert_eq!(underline, drawn("2.8", under.0, under.1), "{quad}");
        let strike_out = line("StrikeOut", quad);
        assert_eq!(strike_out, drawn("2.8", through.0, through.1), "{quad}");
    }
    let slope = "4 18 44 48 10 10 50 40";
    assert_eq!(
        line("Underline", slope),
        drawn("0.7", "9.64 10.48", "49.64 40.48")
    );
    assert_eq!(
        line("StrikeOut", slope),
        drawn("0.7", "7.48 13.36", "47.48 43.36")
    );
}

/// An annotation dictionary written as PDF text, its names interned in
/// `doc`'s table.
pub(crate) fn parsed(doc: &CosDocument, text: &str) -> Dict {
    let mut sink = crate::warn::WarningSink::new();
    let parsed = crate::parse::parse_object_at(text.as_bytes(), 0, doc.names_table(), &mut sink);
    match parsed.object {
        Object::Dict(dict) => dict,
        other => panic!("the test's dictionary did not parse: {other:?}"),
    }
}

pub(super) fn content_of(doc: &CosDocument, text: &str) -> Option<String> {
    form_of(doc, &parsed(doc, text)).map(|stream| text_of(&stream))
}

#[test]
fn a_line_needs_two_distinct_points() {
    let doc = doc();
    for l in ["", "/L [10 10 10]", "/L [10 10 10 10]", "/L [10 10 (x) 20]"] {
        assert_eq!(
            content_of(
                &doc,
                &format!("<< /Subtype /Line /Rect [0 0 100 100] {l} /C [1 0 0] >>")
            ),
            None,
            "a line with {l:?} has no direction to draw"
        );
    }
}

/// An entry that is present and not what its table says declines the
/// appearance rather than being read past. Each base dictionary draws;
/// each variant, one entry spoiled, draws nothing. Were a bad element dropped
/// and the rest re-paired, `/L [10 (x) 50 90 50]` would draw a horizontal
/// line from (10, 50) to (90, 50) that is nowhere in the data.
#[test]
fn a_malformed_entry_declines_the_appearance() {
    let doc = helvetica_form();
    let cases: &[(&str, &[&str])] = &[
        (
            "/Subtype /Line /L [10 50 90 50]",
            &[
                "/L [10 (x) 50 90 50]",
                "/L [10 50 90 50 7]",
                "/L [10 50 90 null]",
                "/LL (x)",
                "/LL 10 /LLE -1",
                "/LL 10 /LLO -1",
                "/LLO [4]",
                "/CA (x)",
                "/ca /Half",
                // Past Annex C's real, written as a real so the parse
                // does not clamp it.
                "/L [10 50 400000000000000000000000000000000000000.0 50]",
            ],
        ),
        (
            "/Subtype /Polygon /Vertices [10 10 20 30 40 50]",
            &[
                "/Vertices [10 10 (x) 20 30 40 50 60]",
                "/Vertices [10 10 20 30 40]",
            ],
        ),
        (
            "/Subtype /PolyLine /Vertices [10 10 20 30 40 50]",
            &["/Vertices [10 10 20 30 40 50 60]", "/LE [/Butt /Bogus]"],
        ),
        (
            "/Subtype /Ink /InkList [[10 10 20 30 40 50]]",
            &[
                "/InkList [[10 10 null 20 30 40]]",
                "/InkList [[10 10 20 30 40 50] (x)]",
            ],
        ),
        (
            "/Subtype /Squiggly /QuadPoints [10 80 90 80 10 20 90 20]",
            &[
                "/QuadPoints [10 80 90 80 10 20 90 (x) 20]",
                "/QuadPoints [10 80 90 80 10 20 90 20 5]",
            ],
        ),
        ("/Subtype /Caret", &["/RD [-1 0 0 0]", "/RD [1 1 1]"]),
        (
            "/Subtype /Circle /C [1 0 0]",
            &["/RD [1 1 1 (x)]", "/BS << /S /D /D [0 0] >>", "/CA (x)"],
        ),
        (
            "/Subtype /Highlight /QuadPoints [10 80 90 80 10 20 90 20]",
            &["/CA (x)"],
        ),
        (
            "/Subtype /FreeText /DA (/Helv 10 Tf 0 g) /Contents (hi) \
             /IT /FreeTextCallout /CL [10 10 20 20] /LE /Butt",
            &[
                "/Q 3",
                "/Q (x)",
                "/Q 1.5",
                "/CL [10 10 (x) 20]",
                "/CL [10 10 20]",
                "/CL [10 10 20 20 30 30 40 40]",
                "/LE /Bogus",
                "/LE [/Butt]",
                "/IT (FreeTextCallout)",
                "/RD [0 0 200 0]",
                "/BS << /S /D /D [-1] >>",
            ],
        ),
    ];
    for (base, variants) in cases {
        let annotation = |extra: &str| format!("<< /Rect [0 0 100 100] {base} {extra} >>");
        assert!(
            content_of(&doc, &annotation("")).is_some(),
            "<< {base} >> draws"
        );
        for variant in *variants {
            assert_eq!(
                content_of(&doc, &annotation(variant)),
                None,
                "<< {base} >> with {variant} declines"
            );
        }
    }
}

/// A dash pattern has as many elements as one is read to have, whether `/BS` or `/Border`
/// states it, and one that has more is no pattern.
#[test]
fn a_dash_pattern_is_as_long_as_one_is_read_to_be() {
    let doc = doc();
    let stated: [fn(&str) -> String; 2] = [
        |dash| format!("/BS << /S /D /D [{dash}] >>"),
        |dash| format!("/Border [0 0 1 [{dash}]]"),
    ];
    for stated in stated {
        let square = |elements: usize| {
            let border = stated("1 ".repeat(elements).trim_end());
            let square = format!("<< /Subtype /Square /Rect [0 0 100 100] /C [1 0 0] {border} >>");
            content_of(&doc, &square)
        };
        let most = crate::limits::MAX_DASH_ELEMENTS;
        let pattern = format!("[{}] 0 d\n", "1 ".repeat(most).trim_end());
        assert!(square(most).is_some_and(|drawn| drawn.contains(&pattern)));
        assert_eq!(square(most + 1), None);
    }
}

/// Figure 60: leader lines move the line proper off `/L`, and its
/// endings go with it — at the line proper's ends, not at `/L`'s points.
/// `/LL 20` from a line travelling east is clockwise of it, down, so the
/// line proper runs along y = 30 and its butts cross it there.
#[test]
fn leader_lines_move_a_lines_endings_with_the_line_proper() {
    let doc = doc();
    let content = content_of(
        &doc,
        "<< /Subtype /Line /Rect [0 0 100 100] /L [10 50 90 50] /LL 20 /C [1 0 0] \
         /LE [/Butt /Butt] >>",
    )
    .expect("a line");
    assert_eq!(
        content,
        "1 0 0 RG\n1 w\n10 50 m\n10 30 l\n90 50 m\n90 30 l\n10 30 m\n90 30 l\nS\n\
         10 27 m\n10 33 l\nS\n90 33 m\n90 27 l\nS\n"
    );
}

/// Table 175's `/LLO` is the gap before the leader lines begin; with no
/// leader lines it offsets nothing, and the line is drawn along `/L`.
#[test]
fn with_no_leader_lines_the_offset_moves_nothing() {
    let doc = doc();
    for ll in ["", "/LL 0"] {
        assert_eq!(
            content_of(
                &doc,
                &format!(
                    "<< /Subtype /Line /Rect [0 0 100 100] /L [10 50 90 50] {ll} /LLO 10 \
                     /LLE 5 /C [1 0 0] >>"
                ),
            )
            .as_deref(),
            Some("1 0 0 RG\n1 w\n10 50 m\n90 50 l\nS\n"),
            "{ll:?}"
        );
    }
}

/// A line with no stroke colour still fills a closed ending with `/IC`,
/// and an open ending — which only a stroke can draw — writes nothing at
/// all. A path left unpainted would be painted by the next operator,
/// which is the square's fill.
#[test]
fn an_ending_with_nothing_to_paint_writes_no_path() {
    let doc = doc();
    let content = content_of(
        &doc,
        "<< /Subtype /Line /Rect [0 0 100 100] /L [10 50 90 50] /C [] /IC [0 0 1] \
         /LE [/OpenArrow /Square] /BS << /W 1 >> >>",
    )
    .expect("the square is still filled");
    assert_eq!(
        content, "0 0 1 rg\n93 53 m\n87 53 l\n87 47 l\n93 47 l\nh\nf\n",
        "only the square, filled"
    );
    assert_eq!(
        content_of(
            &doc,
            "<< /Subtype /Line /Rect [0 0 100 100] /L [10 50 90 50] /C [] \
             /LE [/OpenArrow /Square] >>",
        ),
        None,
        "and with no interior either, nothing is left to draw"
    );
}

/// Every ending, at the last point of a line travelling east, at width 1:
/// each reaches three units from its point.
#[test]
fn each_ending_is_drawn_where_table_176_puts_it() {
    let doc = doc();
    let ending = |name: &str| -> String {
        let content = content_of(
            &doc,
            &format!(
                "<< /Subtype /Line /Rect [0 0 100 100] /L [10 50 90 50] /C [1 0 0] \
                 /IC [0 0 1] /LE [/None /{name}] >>"
            ),
        )
        .expect("a line");
        let after = content
            .split_once("90 50 l\nS\n")
            .map(|(_, rest)| rest.to_owned())
            .expect("the line comes first");
        after
    };
    assert_eq!(ending("None"), "");
    for declined in [
        "[/None /Bogus]",
        "[/Butt]",
        "[/Butt /Butt /Butt]",
        "/Butt",
        "[/Butt 3]",
    ] {
        assert_eq!(
            content_of(
                &doc,
                &format!(
                    "<< /Subtype /Line /Rect [0 0 100 100] /L [10 50 90 50] /C [1 0 0] \
                     /LE {declined} >>"
                )
            ),
            None,
            "/LE {declined} is not two names Table 176 lists"
        );
    }
    assert_eq!(ending("Butt"), "90 53 m\n90 47 l\nS\n");
    assert_eq!(
        ending("Diamond"),
        "93 50 m\n90 53 l\n87 50 l\n90 47 l\nh\nB\n"
    );
    // Tip at the point, back corners six behind it and 6 tan 30 either
    // side.
    assert_eq!(
        ending("OpenArrow"),
        "84 53.4641 m\n90 50 l\n84 46.5359 l\nS\n"
    );
    assert_eq!(
        ending("ClosedArrow"),
        "84 53.4641 m\n90 50 l\n84 46.5359 l\nh\nB\n"
    );
    assert_eq!(
        ending("ROpenArrow"),
        "96 53.4641 m\n90 50 l\n96 46.5359 l\nS\n"
    );
    // Sixty degrees counter-clockwise of east, three either side.
    assert_eq!(ending("Slash"), "91.5 52.5981 m\n88.5 47.4019 l\nS\n");
    assert!(ending("Circle").ends_with("h\nB\n"));
}

/// The first point's ending points the other way: back along the line.
#[test]
fn the_first_ending_points_away_from_the_line() {
    let doc = doc();
    let content = content_of(
        &doc,
        "<< /Subtype /Line /Rect [0 0 100 100] /L [10 50 90 50] /C [1 0 0] \
         /LE [/OpenArrow /None] >>",
    )
    .expect("a line");
    assert!(
        content.ends_with("16 46.5359 m\n10 50 l\n16 53.4641 l\nS\n"),
        "{content}"
    );
}

#[test]
fn a_dash_is_drawn_and_one_that_paints_nothing_is_not() {
    let doc = doc();
    let line = |bs: &str| {
        content_of(
            &doc,
            &format!(
                "<< /Subtype /Line /Rect [0 0 100 100] /L [10 50 90 50] /C [1 0 0] \
                 {bs} /LE [/None /Butt] >>"
            ),
        )
        .expect("a line")
    };
    let dashed = line("/BS << /W 2 /S /D /D [6 4] >>");
    assert!(dashed.contains("2 w\n[6 4] 0 d\n"), "{dashed}");
    assert!(
        dashed.contains("S\n[] 0 d\n"),
        "the ending is drawn solid: {dashed}"
    );
    assert!(
        line("/BS << /W 2 /S /D >>").contains("[3] 0 d\n"),
        "Table 166's default dash"
    );
    assert!(
        line("/Border [0 0 2 [5 1]]").contains("[5 1] 0 d\n"),
        "the legacy /Border's dash"
    );
    for solid in [
        "/BS << /W 2 /S /D /D [] >>",
        "/BS << /W 2 /S /S /D [6 4] >>",
        "/BS << /W 2 /S /B >>",
        "/BS << /W 2 >> /Border [0 0 2 [5 1]]",
        "/Border [0 0 2]",
    ] {
        assert!(!line(solid).contains(" d\n"), "{solid} is drawn solid");
    }
    // A pattern 8.4.3.6 refuses, a style Table 166 does not name, and a
    // border entry of the wrong type are not read past: the line has no
    // appearance rather than a solid one its producer did not ask for.
    for declined in [
        "/BS << /W 2 /S /D /D [0 0] >>",
        "/BS << /W 2 /S /D /D [4 -1] >>",
        "/BS << /W 2 /S /D /D [4 (x)] >>",
        "/BS << /W 2 /S /D /D 4 >>",
        "/BS << /W 2 /S /Q >>",
        "/BS 2",
        "/Border [0 0 2 [0 0]]",
        "/Border (x)",
    ] {
        assert_eq!(
            content_of(
                &doc,
                &format!(
                    "<< /Subtype /Line /Rect [0 0 100 100] /L [10 50 90 50] /C [1 0 0] \
                     {declined} >>"
                ),
            ),
            None,
            "{declined} declines"
        );
    }
}

/// `/CA` selects a graphics state with both opacities, and `/ca` the
/// non-stroking one on its own; a highlight's state carries its blend
/// mode and the opacity together.
#[test]
fn opacity_is_one_graphics_state() {
    let doc = doc();
    let state = |text: &str| -> (String, Dict) {
        let stream = form_of(&doc, &parsed(&doc, text)).expect("an appearance");
        let resources = stream
            .dict
            .get_dict(doc.intern(b"Resources"))
            .and_then(|r| r.get_dict(doc.intern(b"ExtGState")))
            .and_then(|s| s.get_dict(doc.intern(b"GS0")))
            .cloned()
            .expect("a state");
        (text_of(&stream), resources)
    };
    let number = |dict: &Dict, key: &[u8]| dict.get_number(doc.intern(key));

    let (content, gs) = state("<< /Subtype /Line /Rect [0 0 100 100] /L [10 50 90 50] /CA 0.25 >>");
    assert!(content.starts_with("/GS0 gs\n"));
    assert_eq!(number(&gs, b"CA"), Some(0.25));
    assert_eq!(number(&gs, b"ca"), Some(0.25));

    let (_, gs) = state("<< /Subtype /Line /Rect [0 0 100 100] /L [10 50 90 50] /CA 2 /ca 0.5 >>");
    assert_eq!(number(&gs, b"CA"), Some(1.0), "clamped to one");
    assert_eq!(number(&gs, b"ca"), Some(0.5));

    let (content, gs) = state(
        "<< /Subtype /Highlight /Rect [0 0 100 100] /CA 0.5 \
         /QuadPoints [10 60 90 60 10 40 90 40] >>",
    );
    assert_eq!(content.matches(" gs\n").count(), 1, "one state: {content}");
    assert_eq!(
        gs.get_name(doc.intern(b"BM")),
        Some(doc.intern(b"Multiply"))
    );
    assert_eq!(number(&gs, b"CA"), Some(0.5));

    let opaque = form_of(
        &doc,
        &parsed(
            &doc,
            "<< /Subtype /Line /Rect [0 0 100 100] /L [10 50 90 50] /CA 1 >>",
        ),
    )
    .expect("an appearance");
    assert!(!text_of(&opaque).contains(" gs"), "opaque needs no state");
}

/// 12.5.6.8's `/RD` insets the drawn shape within `/Rect` — left, top,
/// right, bottom — before the border is inset by half its width; one
/// Table 177 forbids declines the shape.
#[test]
fn a_shape_is_drawn_inside_its_rect_differences() {
    let doc = doc();
    let square = |rd: &str| {
        content_of(
            &doc,
            &format!("<< /Subtype /Square /Rect [10 20 110 60] /C [1 0 0] /BS << /W 2 >> {rd} >>"),
        )
        .expect("a square")
    };
    assert_eq!(
        square("/RD [5 4 3 2]"),
        "1 0 0 RG\n2 w\n16 23 90 32 re\nS\n"
    );
    assert_eq!(square(""), "1 0 0 RG\n2 w\n11 21 98 38 re\nS\n");
    for declined in [
        "/RD [60 0 50 0]",
        "/RD [0 20 0 20]",
        "/RD [-1 0 0 0]",
        "/RD [1 2 3]",
        "/RD [1 2 3 4 5]",
        "/RD [5 4 (x) 3]",
        "/RD 4",
    ] {
        assert_eq!(
            content_of(
                &doc,
                &format!(
                    "<< /Subtype /Square /Rect [10 20 110 60] /C [1 0 0] /BS << /W 2 >> \
                     {declined} >>"
                ),
            ),
            None,
            "{declined} declines"
        );
    }

    let circle = content_of(
        &doc,
        "<< /Subtype /Circle /Rect [10 20 110 60] /C [1 0 0] /BS << /W 2 >> \
         /RD [10 0 10 0] >>",
    )
    .expect("a circle");
    assert!(circle.contains("\n21 40 m\n"), "{circle}");
}

/// A square's and a circle's border is dashed as a line's is.
#[test]
fn a_shapes_border_is_dashed() {
    let doc = doc();
    let square = content_of(
        &doc,
        "<< /Subtype /Square /Rect [10 20 110 60] /C [1 0 0] \
         /BS << /W 2 /S /D /D [4 2] >> >>",
    )
    .expect("a square");
    assert_eq!(square, "1 0 0 RG\n2 w\n[4 2] 0 d\n11 21 98 38 re\nS\n");
    let circle = content_of(
        &doc,
        "<< /Subtype /Circle /Rect [10 20 110 60] /C [1 0 0] /BS << /W 2 /S /D >> >>",
    )
    .expect("a circle");
    assert!(circle.starts_with("1 0 0 RG\n2 w\n[3] 0 d\n"), "{circle}");
    let unstroked = content_of(
        &doc,
        "<< /Subtype /Square /Rect [10 20 110 60] /IC [0 0 1] /BS << /W 2 /S /D >> >>",
    )
    .expect("a filled square");
    assert!(
        !unstroked.contains(" d\n"),
        "nothing is stroked: {unstroked}"
    );
}

/// 12.5.6.9: a polygon is its vertices joined and closed, filled with
/// `/IC`; a polyline is the same path left open, with no fill.
#[test]
fn a_polygon_is_closed_and_a_polyline_is_not() {
    let doc = doc();
    let drawn = |subtype: &str, rest: &str| {
        content_of(
            &doc,
            &format!(
                "<< /Subtype /{subtype} /Rect [0 0 100 100] \
                 /Vertices [20 20 80 20 50 80] {rest} >>"
            ),
        )
    };
    assert_eq!(
        drawn("Polygon", "/C [1 0 0] /IC [0 0 1] /BS << /W 2 >>").as_deref(),
        Some("1 0 0 RG\n0 0 1 rg\n2 w\n20 20 m\n80 20 l\n50 80 l\nh\nB\n")
    );
    assert_eq!(
        drawn("PolyLine", "/C [1 0 0] /BS << /W 2 >>").as_deref(),
        Some("1 0 0 RG\n2 w\n20 20 m\n80 20 l\n50 80 l\nS\n")
    );
    assert_eq!(
        drawn("Polygon", "").as_deref(),
        Some("0 0 0 RG\n1 w\n20 20 m\n80 20 l\n50 80 l\nh\nS\n"),
        "an absent /C strokes black at the default width"
    );
    assert_eq!(
        drawn("Polygon", "/C [] /IC [0 0 1]").as_deref(),
        Some("0 0 1 rg\n20 20 m\n80 20 l\n50 80 l\nh\nf\n"),
        "a transparent /C fills only"
    );
    assert_eq!(drawn("Polygon", "/C []"), None, "nothing to paint");
    assert_eq!(
        drawn("PolyLine", "/C [] /IC [0 0 1]"),
        None,
        "a polyline's /IC is for its endings, and it has none"
    );
    let dashed = drawn("Polygon", "/BS << /W 2 /S /D >>").expect("a polygon");
    assert!(dashed.contains("2 w\n[3] 0 d\n20 20 m\n"), "{dashed}");
}

#[test]
fn a_polygon_needs_two_distinct_vertices() {
    let doc = doc();
    for subtype in ["Polygon", "PolyLine"] {
        for vertices in [
            "",
            "/Vertices []",
            "/Vertices [10 10]",
            "/Vertices [10 10 10 10 10 10]",
            "/Vertices [10 10 20]",
            "/Vertices 4",
            "/Vertices [10 10 20 20 30]",
            "/Vertices [10 10 (x) 20 30 40 50 60]",
        ] {
            assert_eq!(
                content_of(
                    &doc,
                    &format!("<< /Subtype /{subtype} /Rect [0 0 100 100] {vertices} >>")
                ),
                None,
                "/{subtype} with {vertices:?} joins nothing"
            );
        }
    }
}

/// A polyline's endings face away along its first and last segments,
/// past a vertex written twice: an open arrow pointing west from the
/// first vertex, and a butt across the last segment, which runs north.
#[test]
fn a_polylines_endings_face_along_its_end_segments() {
    let doc = doc();
    let content = content_of(
        &doc,
        "<< /Subtype /PolyLine /Rect [0 0 100 100] /C [1 0 0] /LE [/OpenArrow /Butt] \
         /Vertices [20 20 20 20 80 20 80 70 80 70] >>",
    )
    .expect("a polyline");
    assert_eq!(
        content,
        "1 0 0 RG\n1 w\n20 20 m\n20 20 l\n80 20 l\n80 70 l\n80 70 l\nS\n\
         26 16.5359 m\n20 20 l\n26 23.4641 l\nS\n77 70 m\n83 70 l\nS\n"
    );
    let filled_only = content_of(
        &doc,
        "<< /Subtype /PolyLine /Rect [0 0 100 100] /C [] /IC [0 0 1] \
         /LE [/None /Diamond] /Vertices [20 20 80 20] >>",
    )
    .expect("the diamond is filled");
    assert_eq!(
        filled_only, "0 0 1 rg\n83 20 m\n80 23 l\n77 20 l\n80 17 l\nh\nf\n",
        "a polyline with no stroke draws only its closed endings"
    );
}

/// A squiggly underline, quad by quad: the quad's own frame, the band
/// clipped, and the falling and rising strokes as the dashes of two
/// diagonal lines, painted as one path. A quad sixty high has a band ten high,
/// 1.8 above its baseline, strokes 4.2 thick and ten times the square root of two
/// apart across them.
#[test]
fn a_squiggly_is_two_dashed_diagonals_a_quad() {
    let doc = doc();
    let squiggly = |quads: &str, rest: &str| {
        content_of(
            &doc,
            &format!("<< /Subtype /Squiggly /Rect [0 0 100 100] /QuadPoints [{quads}] {rest} >>"),
        )
    };
    let content = squiggly("10 80 90 80 10 20 90 20", "/C [1 0 0]").expect("a squiggle");
    let head = "1 0 0 RG\nq\n1 0 0 1 10 20 cm\n0 1.8 80 10 re\nW n\n127.2792 w\n\
                [4.2 9.9421] 0 d\n";
    assert!(content.starts_with(head), "{content}");
    assert!(content.ends_with(" l\nS\nQ\n"), "{content}");
    assert_eq!(content.matches("S\n").count(), 1, "{content}");

    // The two lines, each `x y m`, `x y l`.
    let numbers: Vec<f64> = content[head.len()..]
        .split_whitespace()
        .filter_map(|word| word.parse().ok())
        .collect();
    let [fx0, fy0, fx1, fy1, rx0, ry0, rx1, ry1] = numbers[..] else {
        panic!("two lines of two points: {content}");
    };
    assert!(
        ((fy1 - fy0) / (fx1 - fx0) - 1.0).abs() < 1e-3,
        "the falling strokes' line runs up and to the right"
    );
    assert!(
        ((ry1 - ry0) / (rx1 - rx0) + 1.0).abs() < 1e-3,
        "the rising strokes' line runs down and to the right"
    );
    // Each line's first dash is centred on the stroke through (0, 1.8):
    // its start is half a stroke short of it, measured along the line.
    let k = std::f64::consts::FRAC_1_SQRT_2;
    assert!(((fx0 + fy0) * k - (1.8 * k - 2.1)).abs() < 1e-3);
    assert!(((rx0 - ry0) * k - (-1.8 * k - 2.1)).abs() < 1e-3);
    // And each passes through the band's middle, (40, 6.8).
    assert!(((fy0 - fx0) - (6.8 - 40.0)).abs() < 1e-3);
    assert!(((ry0 + rx0) - (6.8 + 40.0)).abs() < 1e-3);

    assert_eq!(
        squiggly("10 80 90 80 10 20 90 20", "")
            .as_deref()
            .map(|c| &c[..8]),
        Some("0 0 0 RG"),
        "black by default, as an underline is"
    );
    // Turned a quarter: the baseline runs up x = 80, the height leftward.
    let turned = squiggly("20 10 20 90 80 10 80 90", "").expect("a squiggle");
    assert!(
        turned.contains("q\n0 1 -1 0 80 10 cm\n0 1.8 80 10 re\n"),
        "{turned}"
    );
    // With the upper-left corner below the baseline, the frame turns
    // over rather than drawing the zigzag outside the quad.
    let flipped = squiggly("10 20 90 20 10 80 90 80", "").expect("a squiggle");
    assert!(
        flipped.contains("q\n1 0 0 -1 10 80 cm\n0 1.8 80 10 re\n"),
        "{flipped}"
    );

    for degenerate in [
        "",
        "10 80 90 80 10 20",
        "10 20 90 20 10 20 90 20",
        "10 80 10 80 10 20 10 20",
    ] {
        assert_eq!(
            squiggly(degenerate, ""),
            None,
            "{degenerate:?} has no frame"
        );
    }
    assert_eq!(
        squiggly(
            "10 20 90 20 10 20 90 20 10 80 90 80 10 20 90 20",
            "/C [1 0 0]"
        ),
        Some(content),
        "a quad with no height is skipped and the next drawn"
    );
}

/// A quad a million points long on text one point high draws the same
/// operators as a short one: what a quad costs does not grow with it.
#[test]
fn a_squiggly_quad_costs_the_same_however_long_it_is() {
    let doc = doc();
    let ops = |quads: &str| {
        let content = content_of(
            &doc,
            &format!("<< /Subtype /Squiggly /Rect [0 0 100 100] /QuadPoints [{quads}] >>"),
        )
        .expect("a squiggle");
        (content.lines().count(), content.len())
    };
    let (short_lines, _) = ops("0 1 10 1 0 0 10 0");
    let (long_lines, long_bytes) = ops("0 1 1000000 1 0 0 1000000 0");
    assert_eq!(short_lines, long_lines);
    assert!(long_bytes < 400, "{long_bytes} bytes");
}

/// 12.5.6.11: the caret fills the rectangle `/RD` leaves inside `/Rect`,
/// from its bottom corners to the middle of its top, alone under `/Sy
/// /None`, which is Table 180's default, and under `/Sy /P` before the
/// paragraph symbol associated with it.
#[test]
fn a_caret_is_drawn_inside_its_rect_differences() {
    let doc = doc();
    let caret = |rest: &str| {
        content_of(
            &doc,
            &format!("<< /Subtype /Caret /Rect [10 10 90 90] {rest} >>"),
        )
    };
    assert_eq!(
        caret("/RD [10 10 10 10] /C [0 0 1]").as_deref(),
        Some("0 0 1 rg\n20 20 m\n50 20 50 50 50 80 c\n50 50 50 20 80 20 c\nh\nf\n")
    );
    assert_eq!(
        caret("").as_deref(),
        Some("0 0 0 rg\n10 10 m\n50 10 50 50 50 90 c\n50 50 50 10 90 10 c\nh\nf\n"),
        "black without /C, in the whole /Rect without /RD"
    );
    assert_eq!(caret("/C []"), None, "a transparent caret draws nothing");
    let alone = caret("").expect("a caret");
    assert_eq!(caret("/Sy /None").as_deref(), Some(alone.as_str()));
    let with_symbol = caret("/Sy /P").expect("a caret and its symbol");
    assert!(with_symbol.starts_with(&alone) && with_symbol.len() > alone.len());
}

/// 12.5.6.13: each path of `/InkList` is a subpath of one stroke, joined
/// with straight lines and round caps and joins; a path of one point is
/// a dot, and an empty one is nothing.
#[test]
fn an_ink_annotation_strokes_each_of_its_paths() {
    let doc = doc();
    let ink = |rest: &str| {
        content_of(
            &doc,
            &format!("<< /Subtype /Ink /Rect [0 0 100 100] {rest} >>"),
        )
    };
    assert_eq!(
        ink("/InkList [[10 20 50 60 90 20] [] [10 80 90 80] [40 40]] /C [0 0 1] /BS << /W 3 >>")
            .as_deref(),
        Some(
            "0 0 1 RG\n3 w\n1 J\n1 j\n10 20 m\n50 60 l\n90 20 l\n10 80 m\n90 80 l\n\
             40 40 m\n40 40 l\nS\n"
        )
    );
    assert_eq!(
        ink("/InkList [[10 20 50 60]] /BS << /W 2 /S /D >>").as_deref(),
        Some("0 0 0 RG\n2 w\n[3] 0 d\n1 J\n1 j\n10 20 m\n50 60 l\nS\n"),
        "black without /C, and dashed"
    );
    for nothing in [
        "/InkList [[10 20 50 60]] /C []",
        "/InkList [[10 20 50 60]] /BS << /W 0 >>",
        "/InkList []",
        "/InkList [[] [7]]",
        "/InkList [10 20 50 60]",
        "/InkList [[10 20 50 60] [10 80 90 80 7]]",
        "/InkList [[10 10 null 20 30 40]]",
        "/InkList 7",
        "",
    ] {
        assert_eq!(ink(nothing), None, "{nothing} draws nothing");
    }
}

/// A stroke that is an object of its own is drawn once, however many references the list
/// has to it and whichever way they go, so that what a file asks for is no more than it
/// holds. One that the list holds twice is there twice, and a reference that leads nowhere
/// is no stroke.
#[test]
fn a_stroke_is_drawn_once_whichever_way_it_is_reached() {
    let mut objects = vec!["[10 20 50 60]", "4 0 R", "5 0 R", "[10 80 90 80]", "8 0 R"];
    // Two hundred ways to the first, each an object of its own.
    objects.extend(["4 0 R"; 200]);
    let doc = form_doc("", &objects);
    let ways: Vec<String> = (9..209).map(|num| format!("{num} 0 R")).collect();
    let ways = format!("[{}]", ways.join(" "));
    let strokes = |list: &str| {
        let ink = format!("<< /Subtype /Ink /Rect [0 0 100 100] /InkList {list} >>");
        content_of(&doc, &ink).map(|content| content.matches(" m\n").count())
    };
    for (list, drawn) in [
        ("[4 0 R]", Some(1)),
        ("[4 0 R 4 0 R]", Some(1)),
        ("[5 0 R 4 0 R]", Some(1)),
        ("[4 0 R 6 0 R]", Some(1)),
        ("[6 0 R 5 0 R]", Some(1)),
        (&ways, Some(1)),
        ("[6 0 R 7 0 R 5 0 R 7 0 R]", Some(2)),
        ("[[10 20 50 60] 4 0 R [10 20 50 60]]", Some(3)),
        ("[8 0 R]", None),
        ("[4 0 R 8 0 R]", None),
        ("[4 0 R 999 0 R]", None),
    ] {
        assert_eq!(strokes(list), drawn, "{list}");
    }
}

/// A one-page file whose interactive form's `/DR` holds `fonts`, with
/// `objects` from object 4 on, all written as PDF text.
pub(crate) fn form_doc(fonts: &str, objects: &[&str]) -> CosDocument {
    form_doc_saying("", fonts, objects)
}

/// [`form_doc`] whose form has the entries `entries` besides.
pub(super) fn form_doc_saying(entries: &str, fonts: &str, objects: &[&str]) -> CosDocument {
    let mut bodies = vec![
        format!(
            "<< /Type /Catalog /Pages 2 0 R \
             /AcroForm << /Fields [] /DR << /Font << {fonts} >> >> {entries} >> >>"
        ),
        "<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] >>".to_owned(),
    ];
    bodies.extend(objects.iter().map(|o| (*o).to_owned()));
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (index, body) in bodies.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", index + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", bodies.len() + 1).as_bytes(),
    );
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            bodies.len() + 1
        )
        .as_bytes(),
    );
    CosDocument::open(out).expect("the form fixture opens")
}

pub(super) const HELVETICA: &str = "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica \
                         /Encoding /WinAnsiEncoding >>";

pub(super) fn helvetica_form() -> CosDocument {
    form_doc("/Helv 4 0 R", &[HELVETICA])
}

/// `/DA`'s font, size and colour, and nothing else from it.
#[test]
fn a_default_appearance_gives_a_font_a_size_and_a_colour() {
    let read = |da: &[u8]| default_appearance(da).map(|d| (d.font, d.size, d.color));
    assert_eq!(
        read(b"/Helv 9 Tf 0 0 1 rg"),
        Some((b"Helv".to_vec(), 9.0, [0.0, 0.0, 1.0]))
    );
    assert_eq!(
        read(b"0.5 g /F1 0 Tf"),
        Some((b"F1".to_vec(), 0.0, [0.5; 3]))
    );
    assert_eq!(
        read(b"/F1 12 Tf 0 1 0 0 k"),
        Some((b"F1".to_vec(), 12.0, [1.0, 0.0, 1.0]))
    );
    assert_eq!(
        read(b"/F1 12 Tf /CS0 cs 1 scn"),
        Some((b"F1".to_vec(), 12.0, [0.0; 3])),
        "a colour this does not read is black"
    );
    assert_eq!(
        read(b"/F1 -3 Tf"),
        None,
        "a negative size is not 12.7.3.3's zero"
    );
    for none in [&b"0 g"[..], b"Tf", b"12 Tf", b"/F1 x Tf", b""] {
        assert!(default_appearance(none).is_none(), "{none:?} names no font");
    }
}

/// 12.5.6.6: the box bordered in the text's colour, and `/Contents`
/// in the `/DA` font, two units in from the border, its first baseline
/// 0.85 of the size below the top; the font is the appearance's own
/// resource, by the reference `/DR` holds.
#[test]
fn a_free_text_is_written_in_its_da_font_inside_its_box() {
    let doc = helvetica_form();
    let annotation = parsed(
        &doc,
        "<< /Subtype /FreeText /Rect [10 10 110 60] /DA (/Helv 10 Tf 0 0 1 rg) \
         /Contents (Hello world) /BS << /W 1 >> >>",
    );
    let stream = form_of(&doc, &annotation).expect("an appearance");
    assert_eq!(
        text_of(&stream),
        "0 0 1 RG\n1 w\n10.5 10.5 99 49 re\nS\n\
         q\n13 13 94 44 re\nW n\nBT\n/Helv 10 Tf\n0 0 1 rg\n11.5 TL\n\
         1 0 0 1 13 48.5 Tm\n(Hello world) Tj\nET\nQ\n"
    );
    let font = stream
        .dict
        .get_dict(doc.intern(b"Resources"))
        .and_then(|r| r.get_dict(doc.intern(b"Font")))
        .and_then(|f| f.get_ref(doc.intern(b"Helv")));
    assert_eq!(font, Some(ObjRef { num: 4, gen: 0 }));
}

/// `/Q`, `/C`, `/RD`, wrapping and a `/DA` size of zero.
#[test]
fn a_free_text_is_aligned_filled_inset_wrapped_and_sized() {
    let doc = helvetica_form();
    let content = |rest: &str| {
        content_of(
            &doc,
            &format!(
                "<< /Subtype /FreeText /DA (/Helv 10 Tf 0 g) /BS << /W 0 >> \
                 /Contents (Hello world) {rest} >>"
            ),
        )
        .expect("an appearance")
    };
    // "Hello world" is 4 945 thousandths of Helvetica, 49.45 at ten
    // points, in a box 96 wide two in from each side of /Rect.
    let wide = "/Rect [10 10 110 60]";
    assert!(content(&format!("{wide} /Q 1")).contains("1 0 0 1 35.275 49.5 Tm\n"));
    assert!(content(&format!("{wide} /Q 2")).contains("1 0 0 1 58.55 49.5 Tm\n"));
    // /C fills the box, inside /RD: left 10, top 5, right 20, bottom 0.
    let filled = content(&format!("{wide} /C [1 1 0] /RD [10 5 20 0]"));
    assert!(
        filled.starts_with("1 1 0 rg\n20 10 70 45 re\nf\n"),
        "{filled}"
    );
    assert!(filled.contains("1 0 0 1 22 44.5 Tm\n"), "{filled}");
    // Too narrow for both words: "world" on a line of its own, the
    // leading of 11.5 below the first; set right, it starts 1.11 left
    // of where "Hello" did, being 1.11 wider.
    let narrow = content("/Rect [10 10 50 60]");
    assert!(
        narrow.contains("11.5 TL\n1 0 0 1 12 49.5 Tm\n(Hello) Tj\nT*\n(world) Tj\n"),
        "{narrow}"
    );
    let right = content("/Rect [10 10 50 60] /Q 2");
    assert!(
        right.contains("1 0 0 1 25.22 49.5 Tm\n(Hello) Tj\n-1.11 0 Td\nT*\n(world) Tj\n"),
        "{right}"
    );
    // A line wholly below the box is not written, nor any after it:
    // in a box sixteen high the third baseline is at -3.5.
    let short = content_of(
        &doc,
        "<< /Subtype /FreeText /DA (/Helv 10 Tf 0 g) /BS << /W 0 >> \
         /Contents (Hello world Hello world) /Rect [10 10 50 30] >>",
    )
    .expect("an appearance");
    assert_eq!(short.matches(") Tj\n").count(), 2, "{short}");
    // A size of zero is the largest of twelve down to four that fits.
    let sized = |rect: &str| {
        content_of(
            &doc,
            &format!(
                "<< /Subtype /FreeText /DA (/Helv 0 Tf 0 g) /BS << /W 0 >> \
                 /Contents (Hello) /Rect {rect} >>"
            ),
        )
        .expect("an appearance")
    };
    assert!(sized("[10 10 110 60]").contains("/Helv 12 Tf\n"));
    assert!(sized("[10 10 110 23]").contains("/Helv 8 Tf\n"));
}

/// The callout of Table 174, drawn only under `/IT /FreeTextCallout`,
/// from the box out to the point it calls, with `/LE` there.
#[test]
fn a_free_text_callout_is_drawn_only_for_that_intent() {
    let doc = helvetica_form();
    let content = |rest: &str| {
        content_of(
            &doc,
            &format!(
                "<< /Subtype /FreeText /Rect [0 0 100 100] /RD [50 0 0 50] \
                 /DA (/Helv 10 Tf 1 0 0 rg) /CL [10 10 10 40 50 70] /LE /Butt {rest} >>"
            ),
        )
        .expect("an appearance")
    };
    let callout = "S\n10 10 m\n10 40 l\n50 70 l\nS\n13 10 m\n7 10 l\nS\n";
    assert!(content("/IT /FreeTextCallout").contains(callout));
    assert!(!content("").contains("10 10 m"), "no intent, no callout");
    assert!(!content("/IT /FreeTextTypeWriter").contains("10 10 m"));
}

/// **A typewriter's text is alone** (Table 174, and the design's look for it), its
/// intent spelled as the table does and as files do: it is where a box with no border has
/// it, with no line round it but one the dictionary states and no ground but `/C`, and
/// it has no callout.
#[test]
fn a_typewriters_text_is_bare_unless_its_entries_say_otherwise() {
    let doc = helvetica_form();
    let content = |intent: &str, rest: &str| {
        let annotation = format!(
            "<< /Subtype /FreeText /Rect [10 10 110 60] /DA (/Helv 10 Tf 1 0 0 rg) \
             /Contents (Hello) /IT /{intent} {rest} >>"
        );
        content_of(&doc, &annotation).expect("an appearance")
    };
    let bare = content("FreeText", "/BS << /W 0 >>");
    let clip = "1 0 0 RG\nq\n12 12 96 46 re\nW n\nBT\n";
    assert!(bare.starts_with(clip), "{bare}");
    assert_ne!(content("FreeText", ""), bare, "a box has 12.5.4's line");
    for intent in ["FreeTextTypeWriter", "FreeTextTypewriter"] {
        assert_eq!(content(intent, ""), bare);
        assert_eq!(content(intent, "/CL [10 10 50 40] /LE /Butt"), bare);
        assert_eq!(
            content(intent, "/C [1 1 0]"),
            content("FreeText", "/C [1 1 0] /BS << /W 0 >>")
        );
        for stated in [
            "/BS << /S /S >>",
            "/BS << /W 2 >>",
            "/BS << /W 1 /S /U >> /C [1 1 0]",
            "/Border [0 0 1]",
            "/Border [4 4 2 [3]]",
        ] {
            assert_eq!(content(intent, stated), content("FreeText", stated));
        }
    }
}

/// The codes a line shows in one font, by the name the font is selected by.
pub(super) type InFont = (String, Vec<u8>);

/// The text object of `content`: each of its lines, and in each the codes it draws
/// in each font.
pub(super) fn lines_in(content: &[u8]) -> Vec<Vec<InFont>> {
    use crate::lexer::{Lexer, TokenKind};
    let mut sink = crate::warn::WarningSink::new();
    let mut lexer = Lexer::new(content);
    let mut lines: Vec<Vec<InFont>> = Vec::new();
    let (mut name, mut font, mut codes) = (Vec::new(), String::new(), Vec::new());
    loop {
        let token = lexer.next_token(&mut sink);
        match token.kind {
            TokenKind::Eof => return lines,
            TokenKind::Name(read) => name = read,
            TokenKind::String(string) => codes.extend_from_slice(&string.bytes),
            TokenKind::Unknown => match &content[token.start as usize..token.end as usize] {
                b"Tf" => font = String::from_utf8_lossy(&name).into_owned(),
                b"Tm" | b"T*" => lines.push(Vec::new()),
                b"Tj" | b"TJ" => {
                    let line = lines.last_mut().expect("a line begun");
                    match line.last_mut() {
                        Some((last, shown)) if *last == font => shown.append(&mut codes),
                        _ => line.push((font.clone(), std::mem::take(&mut codes))),
                    }
                }
                _ => codes.clear(),
            },
            _ => {}
        }
    }
}

/// The font `form` selects by `name`: its dictionary.
pub(super) fn font_in(doc: &CosDocument, form: &StreamData, name: &str) -> Dict {
    let fonts = form
        .dict
        .get_dict(Name::RESOURCES)
        .and_then(|resources| resources.get_dict(doc.intern(b"Font")))
        .expect("its fonts");
    let entry = fonts.get(doc.intern(name.as_bytes())).expect("the font");
    let font = doc.resolve(entry).as_dict().cloned();
    font.expect("a dictionary")
}

/// The name `dict` has under `key`.
pub(super) fn name_in(doc: &CosDocument, dict: &Dict, key: &[u8]) -> Option<String> {
    let name = doc.name_bytes(dict.get_name(doc.intern(key))?)?;
    Some(String::from_utf8_lossy(&name).into_owned())
}

/// A free text whose `/DA` names a font `/DR` does not hold is in the standard font
/// that name is, as far as a name says, and one whose font does not read is in the
/// standard text face nearest to it. A `/DA` with no font, one that is absent and a
/// character nothing draws have no appearance at all, rather than a wrong one.
#[test]
fn a_free_text_without_its_font_is_in_a_standard_one() {
    let form = form_doc(
        "/Helv 4 0 R /Cmp 5 0 R",
        &[
            HELVETICA,
            "<< /Type /Font /Subtype /Type0 /BaseFont /ABCDEF+Garamond-Bold \
             /Encoding /Identity-H /DescendantFonts [] >>",
        ],
    );
    let annotation = |doc: &CosDocument, rest: &str| {
        form_of(
            doc,
            &parsed(
                doc,
                &format!("<< /Subtype /FreeText /Rect [10 10 110 60] /C [1 1 0] {rest} >>"),
            ),
        )
    };
    // The font the /DA names, the name it is drawn under and the font that is.
    for (named, under, base_font) in [
        ("Times", "Times", "Times-Roman"),
        ("TiBo", "TiBo", "Times-Bold"),
        (
            "TimesNewRomanPS-BoldItalicMT",
            "TimesNewRomanPS-BoldItalicMT",
            "Times-BoldItalic",
        ),
        ("CoOb", "CoOb", "Courier-Oblique"),
        ("Arial,Bold", "Arial,Bold", "Helvetica-Bold"),
        ("F7", "F7", "Helvetica"),
        ("Cmp", "T1", "Times-Bold"),
    ] {
        let drawn = annotation(&form, &format!("/DA (/{named} 10 Tf 0 g) /Contents (fine)"));
        let drawn = drawn.unwrap_or_else(|| panic!("{named} is drawn"));
        assert_eq!(
            lines_in(&drawn.data),
            [[(under.to_owned(), b"fine".to_vec())]],
            "{named}"
        );
        let font = font_in(&form, &drawn, under);
        assert_eq!(
            name_in(&form, &font, b"BaseFont").as_deref(),
            Some(base_font)
        );
        assert_eq!(
            name_in(&form, &font, b"Encoding").as_deref(),
            Some("WinAnsiEncoding")
        );
    }
    // What is typed in Symbol is its codes, and what it has none for is in Helvetica.
    let symbols = annotation(&form, "/DA (/Symb 10 Tf 0 g) /Contents (ab\\205)").expect("drawn");
    let symbol = ("Symb".to_owned(), b"ab".to_vec());
    assert_eq!(
        lines_in(&symbols.data),
        [[symbol, ("T2".to_owned(), b"\x96".to_vec())]]
    );
    let font = font_in(&form, &symbols, "Symb");
    assert_eq!(
        name_in(&form, &font, b"BaseFont").as_deref(),
        Some("Symbol")
    );
    assert_eq!(font.get(form.intern(b"Encoding")), None);

    for refused in [
        "/DA (0 g) /Contents (fine)",
        "/Contents (fine)",
        "/DA (/Helv 10 Tf 0 g) /Contents <FEFF0100>",
    ] {
        assert!(annotation(&form, refused).is_none(), "{refused}");
    }
    let bare = doc();
    let drawn = annotation(&bare, "/DA (/Helv 10 Tf 0 g) /Contents (fine)").expect("drawn");
    let font = font_in(&bare, &drawn, "Helv");
    assert_eq!(
        name_in(&bare, &font, b"BaseFont").as_deref(),
        Some("Helvetica"),
        "a file with no form has no /DR"
    );
}

/// What a free text annotation shows its first line with: the codes it draws in
/// each font, the form's `/DR` font named `font` the one its `/DA` asks for.
fn shown(form: &CosDocument, font: &str, contents: &str) -> Vec<(String, Vec<u8>)> {
    let drawn = form_of(
        form,
        &parsed(
            form,
            &format!(
                "<< /Subtype /FreeText /Rect [10 10 110 60] /BS << /W 0 >> \
                 /DA (/{font} 10 Tf 0 g) /Contents {contents} >>"
            ),
        ),
    );
    lines_in(&drawn.expect("an appearance").data).swap_remove(0)
}

/// 9.6.6: a simple font's byte draws the glyph its encoding gives it, so
/// a character is written as the byte the font's own encoding has for
/// it — and, where the font has none, in the standard face nearest to it
/// rather than as another glyph. WinAnsi has `é` at 0xE9 where
/// StandardEncoding has `Ø` and no `é` at all; StandardEncoding's 0x27
/// is a right quote, and its straight one is 0xA9; `/Differences` that
/// move `B` and `C` down to 65 and 66 leave nothing drawing `A`. A symbolic
/// font's codes are its own glyphs, so what is typed in one is that code, where the
/// font has a glyph for it: a standard one, or one its `/Widths` give room.
#[test]
fn a_free_text_is_written_in_the_bytes_its_fonts_encoding_gives() {
    let form = form_doc(
        "/Helv 4 0 R /Std 5 0 R /Dif 6 0 R /Sym 7 0 R /Flag 8 0 R /Wide 10 0 R",
        &[
            HELVETICA,
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica \
             /Encoding << /Differences [65 /B /C] >> >>",
            "<< /Type /Font /Subtype /Type1 /BaseFont /Symbol >>",
            "<< /Type /Font /Subtype /TrueType /BaseFont /Arial \
             /Encoding /WinAnsiEncoding /FontDescriptor 9 0 R >>",
            "<< /Type /FontDescriptor /FontName /Arial /Flags 4 >>",
            "<< /Type /Font /Subtype /TrueType /BaseFont /Marks /FirstChar 97 \
             /LastChar 99 /Widths [500 0 700] /FontDescriptor 11 0 R >>",
            "<< /Type /FontDescriptor /FontName /Marks /Flags 4 >>",
        ],
    );
    type Drawn<'a> = (&'a str, &'a [u8]);
    // (the font asked for, the text, what draws it)
    let cases: [(&str, &str, &[Drawn<'_>]); 10] = [
        ("Helv", "(caf\\351)", &[("Helv", b"caf\xE9")]),
        ("Std", "(caf\\351)", &[("Std", b"caf"), ("T2", b"\xE9")]),
        ("Std", "(it's)", &[("Std", b"it\xA9s")]),
        ("Dif", "(AB)", &[("T2", b"A"), ("Dif", b"A")]),
        ("Dif", "(BC)", &[("Dif", b"AB")]),
        ("Sym", "(abc)", &[("Sym", b"abc")]),
        ("Sym", "<FEFF03B1>", &[("Sym", b"a")]),
        ("Flag", "(abc)", &[("Flag", b"abc")]),
        (
            "Wide",
            "(abc)",
            &[("Wide", b"a"), ("T2", b"b"), ("Wide", b"c")],
        ),
        // 0x90 in PDFDocEncoding is a right quote, above a byte as a
        // character and in WinAnsi at 0x92.
        ("Helv", "(it\\220s)", &[("Helv", b"it\x92s")]),
    ];
    for (font, contents, want) in cases {
        let want: Vec<(String, Vec<u8>)> = want
            .iter()
            .map(|(font, codes)| ((*font).to_owned(), codes.to_vec()))
            .collect();
        assert_eq!(shown(&form, font, contents), want, "/{font} {contents}");
    }
}

/// The lines [`wrap`] makes of the paragraphs of `text` in a box `width` wide, each
/// character as wide as `advance` says, until there are `take`.
fn lines_of(text: &str, advance: impl Fn(char) -> f64, width: f64, take: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut measure = |_: usize, c: char| advance(c);
    for paragraph in paragraphs(text) {
        let more = wrap(paragraph, &mut measure, width, &mut |line| {
            lines.push(paragraph[line].to_owned());
            lines.len() < take
        });
        if !more {
            break;
        }
    }
    lines
}

/// `wrap` hands its lines over one at a time and stops when told to: a
/// million characters in a box narrower than any of them is a million
/// lines, and a caller that takes three has had three made. The spaces
/// a line breaks at belong to neither line.
#[test]
fn wrapping_stops_when_the_caller_does_and_drops_the_spaces_it_breaks_at() {
    let lines = |text: &str, width: f64, take: usize| {
        lines_of(text, |c| if c == ' ' { 2.0 } else { 5.0 }, width, take)
    };
    let long = "M".repeat(1_000_000);
    assert_eq!(lines(&long, 0.5, 3), ["M", "M", "M"]);
    assert_eq!(lines(&long, 0.5, usize::MAX).len(), 1_000_000);
    assert_eq!(lines("Hello  world", 30.0, 9), ["Hello", "world"]);
    assert_eq!(lines("Hello   world ", 100.0, 9), ["Hello   world"]);
    assert_eq!(lines("ab\n\ncd", 100.0, 9), ["ab", "", "cd"]);
}

/// A line is broken sooner where, on a line of its own, it is longer than its
/// characters say in their paragraph: here every line but the last by two for the
/// letter it ends in, which is not joined to the next.
#[test]
fn a_line_longer_than_its_characters_say_is_broken_sooner() {
    struct Joined<'t>(&'t str);
    impl Measure for Joined<'_> {
        fn advance(&mut self, _at: usize, c: char) -> f64 {
            if c == ' ' {
                1.0
            } else {
                3.0
            }
        }
        fn length(&mut self, line: Range<usize>) -> Option<f64> {
            let more = if line.end < self.0.len() { 2.0 } else { 0.0 };
            Some(
                line.map(|at| self.advance(at, char::from(self.0.as_bytes()[at])))
                    .sum::<f64>()
                    + more,
            )
        }
    }
    let lines = |text: &str, width: f64| {
        let mut lines = Vec::new();
        wrap(text, &mut Joined(text), width, &mut |line| {
            lines.push(text[line].to_owned());
            true
        });
        lines
    };
    // Three letters are nine wide, and eleven at a line's end.
    assert_eq!(lines("abcdefgh", 11.0), ["abc", "def", "gh"]);
    assert_eq!(lines("abcdefgh", 10.0), ["ab", "cd", "ef", "gh"]);
    // Two words are thirteen wide and fifteen at a line's end.
    assert_eq!(lines("ab cd ef", 15.0), ["ab cd", "ef"]);
    assert_eq!(lines("ab cd ef", 14.0), ["ab", "cd ef"]);
    // A letter that is too long alone is a line all the same.
    assert_eq!(lines("abc", 4.0), ["a", "b", "c"]);
}

/// One kind of typographic character unit each, as UAX #29 and its one
/// tailoring make them: a letter and a nonspacing, a spacing and an
/// enclosing mark, a letter and a ZWJ, a Hangul syllable written in jamo,
/// a conjunct, an emoji and its modifier, an emoji ZWJ sequence, a flag,
/// and Myanmar's vowel sign AA on its letter.
const UNITS: [&str; 10] = [
    "e\u{301}",
    "\u{915}\u{93f}",
    "a\u{20dd}",
    "a\u{200d}",
    "\u{1100}\u{1161}\u{11a8}",
    "\u{915}\u{94d}\u{924}",
    "\u{1f44d}\u{1f3fd}",
    "\u{1f469}\u{200d}\u{1f4bb}",
    "\u{1f1ec}\u{1f1e7}",
    "\u{1019}\u{102c}",
];

/// Every line `wrap` makes of `text` at `width`, five units a character.
fn wrapped(text: &str, width: f64) -> Vec<String> {
    lines_of(text, |_| 5.0, width, usize::MAX)
}

/// **A word wider than the box breaks between its units, never inside
/// one** (UAX #29, and `css-text-3` §5.5's rule that no soft wrap
/// opportunity falls inside a typographic character unit): three of each
/// kind of unit in a box one character wide make three lines of one whole
/// unit each, overflowing, where a break between any two characters
/// parted every one of them. And a plain word is broken into as many
/// characters as fit: `abcdefgh` in three is `abc`, `def` and `gh`.
#[test]
fn a_word_wider_than_the_box_breaks_between_its_units() {
    for unit in UNITS {
        assert_eq!(
            wrapped(&unit.repeat(3), 7.0),
            vec![unit.to_owned(); 3],
            "{unit:?}"
        );
    }
    assert_eq!(wrapped("abcdefgh", 15.0), ["abc", "def", "gh"]);
}

/// **A line breaks where UAX #14 allows and only there, past the
/// spaces**: after a hyphen, between two ideographs, not between a letter
/// and an emoji modifier UAX #14 would break before but that is the
/// letter's own unit, and at each mandatory break — line feed, carriage
/// return with or without its line feed, next line, line and paragraph
/// separator, vertical tab, form feed — each its own line's end, a
/// trailing one leaving an empty last line.
#[test]
fn a_line_breaks_where_uax14_allows() {
    assert_eq!(wrapped("well-known", 25.0), ["well-", "known"]);
    assert_eq!(
        wrapped("\u{6771}\u{4eac}\u{90fd}", 7.0),
        ["\u{6771}", "\u{4eac}", "\u{90fd}"]
    );
    assert_eq!(
        wrapped("a\u{1f3fd}a\u{1f3fd}", 7.0),
        ["a\u{1f3fd}", "a\u{1f3fd}"]
    );
    assert_eq!(
        wrapped("a\nb\rc\r\nd\u{85}e\u{2028}f\u{2029}g\u{b}h\u{c}i\n", 100.0),
        ["a", "b", "c", "d", "e", "f", "g", "h", "i", ""]
    );
    assert_eq!(wrapped("ab cd ef", 27.0), ["ab cd", "ef"]);
}

/// A form whose `/Mk` font draws, past WinAnsi's Latin, every character
/// [`UNITS`] holds — at codes 128 to 145, by `/Differences` naming each
/// glyph by its AGL `uniXXXX` or `uXXXXX` name — every code 500 wide.
fn marks_form() -> CosDocument {
    let names = [
        "uni0301", "uni200D", "uni1100", "uni1161", "uni11A8", "u1F1EC", "u1F1E7", "u1F469",
        "u1F4BB", "uni20DD", "uni093F", "uni0915", "uni094D", "uni0924", "u1F44D", "u1F3FD",
        "uni1019", "uni102C",
    ];
    let differences: String = names.iter().map(|name| format!(" /{name}")).collect();
    let widths = vec!["500"; 145 - 32 + 1].join(" ");
    form_doc(
        "/Mk 4 0 R",
        &[&format!(
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /FirstChar 32 \
             /LastChar 145 /Widths [{widths}] /Encoding << /BaseEncoding \
             /WinAnsiEncoding /Differences [128{differences}] >> >>"
        )],
    )
}

/// What each line a free text annotation in [`marks_form`]'s `/Mk` at ten
/// points shows, in order, as fonts and codes: `/Contents` is `contents` as
/// a UTF-16 text string, in a box whose inside is `inside` units wide.
fn free_text_lines(form: &CosDocument, contents: &str, inside: f64) -> Option<Vec<Vec<InFont>>> {
    let hex: String = contents
        .encode_utf16()
        .map(|unit| format!("{unit:04X}"))
        .collect();
    let annotation = parsed(
        form,
        &format!(
            "<< /Subtype /FreeText /Rect [10 10 {} 300] /BS << /W 0 >> \
             /DA (/Mk 10 Tf 0 g) /Contents <FEFF{hex}> >>",
            10.0 + inside + 4.0
        ),
    );
    Some(lines_in(&synthesize(form, &annotation)?.form.data))
}

/// **A free text annotation breaks its lines between units and where
/// UAX #14 allows**, as [`wrap`] does: three of each kind of unit in a
/// box one ten-point character wide show three lines of one whole unit
/// each, in the bytes the font draws them with, a joiner drawn as nothing; a
/// plain word is broken into as many letters as fit; `well-known` breaks after its
/// hyphen; and a line separator, which the encoding has no byte for, ends a line and
/// is not drawn. Jamo are drawn as the syllable they spell, which `/Mk` has no code
/// for and a font of a Korean collection has; and a unit only shaping draws — a vowel
/// sign before its consonant, a conjunct — has no program here, and is not drawn.
#[test]
fn a_free_text_breaks_between_units_and_where_uax14_allows() {
    let form = marks_form();
    let in_font = |font: &str, codes: &[u8]| vec![(font.to_owned(), codes.to_vec())];
    // The unit, and the codes its characters have in /Mk.
    let drawn: [(&str, Option<&[u8]>); 9] = [
        (UNITS[0], Some(b"e\x80")),
        (UNITS[1], None),
        (UNITS[2], Some(b"a\x89")),
        (UNITS[3], Some(b"a")),
        (UNITS[5], None),
        (UNITS[6], Some(b"\x8E\x8F")),
        (UNITS[7], Some(b"\x87\x88")),
        (UNITS[8], Some(b"\x85\x86")),
        (UNITS[9], Some(b"\x90\x91")),
    ];
    for (unit, codes) in drawn {
        assert_eq!(
            free_text_lines(&form, &unit.repeat(3), 7.0),
            codes.map(|codes| vec![in_font("Mk", codes); 3]),
            "{unit:?}"
        );
    }
    #[cfg(feature = "cmap-predefined")]
    {
        let syllables = free_text_lines(&form, &UNITS[4].repeat(3), 7.0).expect("syllables");
        let korean = &syllables[0][0].0;
        assert_eq!(syllables, vec![in_font(korean, b"\xAC\x01"); 3]);
        assert_ne!(korean, "Mk");
    }
    for (text, inside, want) in [
        ("abcdefgh", 15.0, vec!["abc", "def", "gh"]),
        ("well-known", 25.0, vec!["well-", "known"]),
        ("ab\u{2028}cd", 100.0, vec!["ab", "cd"]),
    ] {
        let want = want.into_iter().map(|line| in_font("Mk", line.as_bytes()));
        assert_eq!(
            free_text_lines(&form, text, inside),
            Some(want.collect()),
            "{text:?}"
        );
    }
}

/// **Each line reads only as far as it reaches**: a paragraph of a
/// million words breaks its first three lines over a start of it, and a
/// caller that takes three has had three made — the whole paragraph's
/// opportunities are never decided for them.
#[test]
fn a_long_paragraph_is_read_only_as_far_as_its_lines() {
    let long = "word ".repeat(1_000_000);
    let mut lines = Vec::new();
    let mut breaks = Opportunities::new(&long);
    let mut measure = |_: usize, _: char| 5.0;
    let mut start = 0;
    while lines.len() < 3 {
        let end = line_end(&long, start, &mut measure, 52.0, &mut breaks);
        lines.push(long[start..end].trim_end_matches(' ').to_owned());
        start = end;
    }
    assert_eq!(lines, ["word word", "word word", "word word"]);
    assert!(
        breaks.read < 1024,
        "{} bytes were read for three lines",
        breaks.read
    );
}

/// Set against the right of a box too narrow for both words, the first
/// line ends at its last letter however many spaces followed it.
#[test]
fn a_line_set_right_ends_at_its_last_character() {
    let doc = helvetica_form();
    let right = |contents: &str| {
        content_of(
            &doc,
            &format!(
                "<< /Subtype /FreeText /DA (/Helv 10 Tf 0 g) /BS << /W 0 >> \
                 /Rect [10 10 50 60] /Q 2 /Contents ({contents}) >>"
            ),
        )
        .expect("an appearance")
    };
    assert!(right("Hello world").contains("1 0 0 1 25.22 49.5 Tm\n(Hello) Tj\n"));
    let doubled = right("Hello  world");
    assert!(
        doubled.contains("1 0 0 1 25.22 49.5 Tm\n(Hello) Tj\n"),
        "{doubled}"
    );
}

/// `/DA` is lexed as the content stream it is (7.2): a name's `#`
/// escapes are decoded to find it in `/DR` and written back escaped, a
/// delimiter ends a name rather than joining it, and a number 7.3.3 does
/// not allow — an exponent — makes the string unreadable.
#[test]
fn a_default_appearance_is_lexed_as_a_content_stream() {
    let form = form_doc("/F#281 4 0 R /Helv 4 0 R", &[HELVETICA]);
    let annotation = |da: &str| {
        parsed(
            &form,
            &format!(
                "<< /Subtype /FreeText /Rect [10 10 110 60] /BS << /W 0 >> \
                 /DA ({da}) /Contents (hi) >>"
            ),
        )
    };
    let stream = form_of(&form, &annotation("/F#281 10 Tf 0 g")).expect("an appearance");
    assert!(
        text_of(&stream).contains("BT\n/F#281 10 Tf\n"),
        "{}",
        text_of(&stream)
    );
    let key = stream
        .dict
        .get_dict(form.intern(b"Resources"))
        .and_then(|r| r.get_dict(form.intern(b"Font")))
        .and_then(|f| f.get_ref(form.intern(b"F(1")));
    assert_eq!(key, Some(ObjRef { num: 4, gen: 0 }));
    for unread in [
        "/F\\(1 10 Tf 0 g",
        "/Helv 1e1 Tf 0 g",
        "/Helv 10 Tf 0 g \\)",
        "/Helv 10 Tf 400000000000000000000000000000000000000.0 g",
    ] {
        assert!(form_of(&form, &annotation(unread)).is_none(), "{unread}");
    }
}

/// What sets a look's text (`docs/design/annotation-looks.md`, Text): the
/// annotation's `/DA`, or the face of the form's where it has none, and
/// Helvetica where neither names a font; a font the form has not is the standard one
/// it is named for, and a `/DA` that is not one sets nothing.
#[test]
fn a_looks_text_is_set_by_its_da_or_in_the_forms_face() {
    let fonts = [HELVETICA, "<< /Type /Font /Subtype /Type0 >>"];
    let plain = form_doc("/F1 4 0 R /F2 5 0 R", &fonts);
    let saying = form_doc_saying("/DA (/F1 7 Tf 0 0 1 rg)", "/F1 4 0 R", &fonts);
    let broken = form_doc_saying("/DA (nothing)", "/F1 4 0 R", &fonts);
    let lacking = form_doc_saying("/DA (/Cour 7 Tf)", "/F1 4 0 R", &fonts);
    // A caption is as large as nine and in its line's colour where nothing says so.
    // (the document, the annotation's entries, how its caption's text begins)
    let cases = [
        (
            &plain,
            "/DA (/F1 9 Tf 1 0 0 rg)",
            Some("/F1 9 Tf\n1 0 0 rg\n"),
        ),
        (&plain, "", Some("/Helv 9 Tf\n0 1 0 rg\n")),
        // A font the form has not still says how large and in what colour.
        (
            &plain,
            "/DA (/Arial 14 Tf 0.5 g)",
            Some("/Arial 14 Tf\n0.5 0.5 0.5 rg\n"),
        ),
        // The form's size and colour are for its fields.
        (&saying, "", Some("/F1 9 Tf\n0 1 0 rg\n")),
        (&saying, "/DA (/F1 8 Tf)", Some("/F1 8 Tf\n0 0 0 rg\n")),
        (&broken, "", Some("/Helv 9 Tf\n0 1 0 rg\n")),
        (&lacking, "", Some("/Helv 9 Tf\n0 1 0 rg\n")),
        (&plain, "/DA (/F2 8 Tf)", Some("/T1 8 Tf\n0 0 0 rg\n")),
        (&plain, "/DA (nothing)", None),
        (&plain, "/DA /F1", None),
    ];
    let caption = |doc: &CosDocument, entries: &str| {
        content_of(
            doc,
            &format!(
                "<< /Subtype /Line /Rect [0 0 200 40] /L [10 10 190 10] /C [0 1 0] \
                 /Cap true /Contents (caf\\351 \\204 \\2405) {entries} >>"
            ),
        )
        .expect("the line itself")
    };
    for (doc, entries, want) in cases {
        let content = caption(doc, entries);
        let begun = content.split_once("BT\n").map(|(_, text)| text);
        match want {
            Some(want) => {
                let begun = begun.unwrap_or_else(|| panic!("{entries} has a caption"));
                assert!(begun.starts_with(want), "{entries}: {begun}");
            }
            None => assert_eq!(begun, None, "{entries}"),
        }
    }
    // The font of its own is one a reader has, and says how it is encoded.
    assert!(caption(&plain, "").contains("(caf\u{fffd} \u{fffd} \u{fffd}5) Tj\n"));
}

/// One dictionary carrying every geometric entry 12.5.6 reads, for the
/// subtype given: whatever a subtype could draw from, it has.
fn everything(subtype: &str) -> String {
    format!(
        "<< /Subtype /{subtype} /Rect [10 10 90 90] /C [1 0 0] /IC [0 0 1] \
         /BS << /W 2 >> /QuadPoints [10 60 90 60 10 40 90 40] /L [10 50 90 50] \
         /Vertices [20 20 80 20 50 80] /InkList [[10 20 50 60]] /RD [1 1 1 1] \
         /DA (/Helv 10 Tf 0 g) /Contents (text) /Name /Draft >>"
    )
}

/// 12.5.6's subtypes whose appearance no dictionary determines are
/// declined, even handed every entry the others draw from.
#[test]
fn the_subtypes_no_dictionary_determines_are_declined() {
    let doc = helvetica_form();
    for subtype in UNDETERMINED_SUBTYPES {
        assert_eq!(
            content_of(&doc, &everything(subtype)),
            None,
            "/{subtype} is declined"
        );
    }
}

/// Every subtype ISO 32000-1 12.5.6 and ISO 32000-2 name is either drawn
/// from the dictionary above, named in `UNDETERMINED_SUBTYPES`, or
/// `Link`, which draws no border by 12.5.6.5's convention — so a subtype
/// added to neither list is a test failure rather than a silent `None`.
#[test]
fn every_subtype_of_12_5_6_is_drawn_or_declined() {
    let doc = helvetica_form();
    const ALL: &[&str] = &[
        "Text",
        "Link",
        "FreeText",
        "Line",
        "Square",
        "Circle",
        "Polygon",
        "PolyLine",
        "Highlight",
        "Underline",
        "Squiggly",
        "StrikeOut",
        "Caret",
        "Stamp",
        "Ink",
        "Popup",
        "FileAttachment",
        "Sound",
        "Movie",
        "Screen",
        "Widget",
        "PrinterMark",
        "TrapNet",
        "Watermark",
        "3D",
        "Redact",
        "Projection",
        "RichMedia",
    ];
    let mut drawn = 0;
    for subtype in ALL {
        let declined = UNDETERMINED_SUBTYPES.contains(subtype) || *subtype == "Link";
        let content = content_of(&doc, &everything(subtype));
        assert_eq!(
            content.is_none(),
            declined,
            "/{subtype} is {}",
            if declined { "declined" } else { "drawn" }
        );
        drawn += usize::from(!declined);
    }
    assert_eq!(drawn, 25, "what is drawn, and Link draws none");
    assert_eq!(ALL.len(), drawn + 1 + UNDETERMINED_SUBTYPES.len());
}

/// Whether this crate's lexer reads `data` to its end without a single
/// leniency: every number one 7.3.3 allows, every name escaped, every
/// string closed and no stray delimiter.
fn lexes_cleanly(data: &[u8]) -> bool {
    let mut sink = crate::warn::WarningSink::new();
    let mut lexer = crate::lexer::Lexer::new(data);
    loop {
        let token = lexer.next_token(&mut sink);
        if token.is_eof() {
            return sink.is_empty();
        }
        if matches!(token.kind, crate::lexer::TokenKind::Unknown)
            && data
                .get(token.start as usize)
                .is_none_or(|b| crate::lexer::is_delimiter(*b))
        {
            return false;
        }
    }
}

/// Ruling 1, over every subtype this draws and a few it does not: no
/// numbers a dictionary can hold — none, too few, too many, negative,
/// enormous, infinite, not a number — make synthesis panic, and what it
/// writes holds no number a tokenizer would refuse and stays small when
/// the dictionary is.
#[test]
fn synthesis_never_panics_whatever_the_numbers() {
    use proptest::prelude::*;
    use proptest::test_runner::{Config, TestRunner};

    let docs = [
        doc(),
        // An image, and forms of a size, of none, of every size there is and
        // of one no matrix keeps.
        form_doc(
            "/Helv 4 0 R",
            &[
                HELVETICA,
                "<< /Subtype /Image /Width 3 /Height 2 >>",
                "<< /Subtype /Form /BBox [0 0 40 20] /Matrix [0 1 -1 0 5 5] >>",
                "<< /Subtype /Form /BBox [5 5 5 5] >>",
                "<< /Subtype /Form /BBox [-3e38 -3e38 3e38 3e38] >>",
                "<< /Subtype /Form /BBox [0 0 9 9] /Matrix [0 0 0 0 1 1] >>",
            ],
        ),
    ];
    const SUBTYPES: &[&[u8]] = &[
        b"Highlight",
        b"Underline",
        b"StrikeOut",
        b"Squiggly",
        b"Square",
        b"Circle",
        b"Text",
        b"Link",
        b"Line",
        b"Polygon",
        b"PolyLine",
        b"Caret",
        b"Ink",
        b"FreeText",
        b"Stamp",
        b"FileAttachment",
        b"Sound",
        b"Popup",
        b"Watermark",
        b"Redact",
        b"Movie",
        b"Screen",
        b"3D",
        b"RichMedia",
        b"PrinterMark",
        b"Projection",
        b"Trapezium",
    ];
    let number = prop_oneof![
        4 => -200.0..200.0f64,
        1 => Just(0.0),
        1 => Just(-0.0),
        1 => Just(1e300),
        1 => Just(-1e300),
        1 => Just(1e-300),
        1 => Just(f64::NAN),
        1 => Just(f64::INFINITY),
        1 => Just(f64::NEG_INFINITY),
    ];
    let strategy = (
        0..SUBTYPES.len(),
        proptest::collection::vec(number, 0..24),
        0usize..10,
        any::<bool>(),
        // A `/DA` of arbitrary bytes, in place of the well-formed one
        // when the flag says so: the string is lexed (7.2), and
        // whatever it holds must lex to an answer or to none.
        proptest::option::of(proptest::collection::vec(any::<u8>(), 0..40)),
    );
    let mut runner = TestRunner::new(Config {
        cases: 768,
        failure_persistence: None,
        ..Config::default()
    });
    let result = runner.run(&strategy, |(which, values, take, form, raw_da)| {
        let doc = &docs[usize::from(form)];
        let name = |n: &[u8]| Object::Name(doc.intern(n));
        let real = |i: usize| Object::Real(values.get(i).copied().unwrap_or(1.0));
        let array = |from: usize, len: usize| {
            Object::Array(
                values
                    .iter()
                    .skip(from)
                    .take(len)
                    .map(|v| Object::Real(*v))
                    .collect(),
            )
        };
        let mut style = Dict::new();
        style.insert(doc.intern(b"W"), real(5));
        const STYLES: [&[u8]; 4] = [b"D", b"B", b"I", b"U"];
        style.insert(doc.intern(b"S"), name(STYLES[take % 4]));
        style.insert(doc.intern(b"D"), array(6, take));
        let mut dict = Dict::new();
        dict.insert(doc.intern(b"Subtype"), name(SUBTYPES[which]));
        dict.insert(doc.intern(b"Rect"), array(0, 4));
        dict.insert(doc.intern(b"QuadPoints"), array(0, values.len()));
        dict.insert(doc.intern(b"Vertices"), array(1, values.len()));
        dict.insert(doc.intern(b"L"), array(2, 4));
        dict.insert(doc.intern(b"CL"), array(0, take));
        dict.insert(doc.intern(b"RD"), array(3, 4));
        dict.insert(doc.intern(b"C"), array(0, take.min(5)));
        dict.insert(doc.intern(b"IC"), array(1, take.min(5)));
        dict.insert(
            doc.intern(b"InkList"),
            Object::Array(vec![array(0, take), array(take, values.len())]),
        );
        // A border the older way, with radii to its corners.
        if take % 5 == 2 {
            let border = vec![real(13), real(14), real(5), array(6, take)];
            dict.insert(doc.intern(b"Border"), Object::Array(border));
        } else {
            dict.insert(doc.intern(b"BS"), Object::Dict(style));
        }
        for (key, index) in [
            (&b"LL"[..], 7),
            (b"LLE", 8),
            (b"LLO", 9),
            (b"CA", 10),
            (b"ca", 11),
        ] {
            dict.insert(doc.intern(key), real(index));
        }
        dict.insert(
            doc.intern(b"LE"),
            Object::Array(vec![name(b"ClosedArrow"), name(b"Slash")]),
        );
        // Of polygons and polylines, some are dimensions and show their words.
        let intent: Option<&[u8]> = match SUBTYPES[which] {
            b"FreeText" => Some(b"FreeTextCallout"),
            b"Polygon" if take % 3 != 0 => Some(b"PolygonDimension"),
            b"PolyLine" if take % 3 != 0 => Some(b"PolyLineDimension"),
            _ => None,
        };
        if let Some(intent) = intent {
            dict.insert(doc.intern(b"IT"), name(intent));
        }
        // A path with a curve in it, in the place of the vertices and the ink.
        if take % 5 == 4 {
            let path = vec![array(0, 2), array(2, 6), array(8, 2)];
            dict.insert(doc.intern(b"Path"), Object::Array(path));
        }
        // `take` runs to nine, and each of these is some look's.
        const NAMES: [&[u8]; 10] = [
            b"NotForPublicRelease",
            b"Comment",
            b"Paperclip",
            b"SB_A1",
            b"Key",
            b"Mic",
            b"@~|",
            b"\xff",
            b"Tag",
            b"Paragraph",
        ];
        dict.insert(doc.intern(b"Name"), name(NAMES[take]));
        dict.insert(doc.intern(b"Q"), Object::Int(take as i64 - 3));
        let size = values.get(12).copied().unwrap_or(10.0);
        let da = raw_da
            .unwrap_or_else(|| format!("/Helv {size:?} Tf {size:?} {size:?} 0 rg").into_bytes());
        dict.insert(
            doc.intern(b"DA"),
            Object::String(crate::object::PdfString::literal(da)),
        );
        for key in [&b"Contents"[..], b"OverlayText"] {
            dict.insert(
                doc.intern(key),
                Object::String(crate::object::PdfString::literal(
                    b"MMM MMM\nMM M MMMMMMMMMMMM".to_vec(),
                )),
            );
        }
        dict.insert(doc.intern(b"Repeat"), Object::Bool(take % 2 == 0));
        dict.insert(doc.intern(b"Sy"), name([&b"P"[..], b"None"][take % 2]));
        dict.insert(doc.intern(b"Cap"), Object::Bool(take % 3 != 0));
        dict.insert(doc.intern(b"CP"), name([&b"Inline"[..], b"Top"][take % 2]));
        if take > 3 {
            dict.insert(doc.intern(b"CO"), array(14, 2));
        }
        dict.insert(doc.intern(b"MN"), name(NAMES[take]));
        // What a poster is drawn from: an image, an icon and how it is fitted,
        // a view and its box.
        let made = |entries: Vec<(&[u8], Object)>| {
            let entries = entries.into_iter().map(|(k, v)| (doc.intern(k), v));
            Object::Dict(entries.collect())
        };
        let object = |num: usize| Object::Ref(ObjRef::new(num as u32, 0));
        let turn = Object::Int(90 * (take as i64 - 4));
        let fit = made(vec![
            (b"SW", name([&b"A"[..], b"B", b"S", b"N"][take % 4])),
            (b"S", name([&b"A"[..], b"P"][take % 2])),
            (b"FB", Object::Bool(take > 4)),
        ]);
        let view = made(vec![(
            b"BG",
            made(vec![
                (b"C", array(3, 3)),
                (b"EA", Object::Bool(take % 3 == 0)),
            ]),
        )]);
        for (key, value) in [
            (
                &b"Movie"[..],
                made(vec![
                    (b"Poster", object(5)),
                    (b"Rotate", turn.clone()),
                    (b"Aspect", array(take, 2)),
                ]),
            ),
            (
                b"MK",
                made(vec![
                    (b"I", object(6 + take % 5)),
                    (b"R", turn),
                    (b"BG", array(1, take.min(5))),
                    (b"IF", fit),
                ]),
            ),
            (b"3DV", view),
            (b"3DB", array(2, 4)),
        ] {
            if take != 9 {
                dict.insert(doc.intern(key), value);
            }
        }

        // A cloud, whose size its bounds give and not the dictionary's.
        let cloudy = take % 4 == 1;
        if cloudy {
            let effect = made(vec![(b"S", name(b"C")), (b"I", real(13))]);
            dict.insert(doc.intern(b"BE"), effect);
        }

        let most = if cloudy { 4 << 20 } else { 64 << 10 };
        let look = synthesize(doc, &dict).map(|drawn| (drawn.form, most));
        // A repeated overlay is as long as its region has room for, up to the
        // characters `redact.rs` stops at.
        let left = rect_of(doc, &dict)
            .filter(|_| SUBTYPES[which] == b"Redact")
            .and_then(|rect| redaction_overlay(doc, &dict, rect))
            .map(|drawn| (drawn.form, 8 << 20));
        for (stream, most) in look.into_iter().chain(left) {
            let text = String::from_utf8_lossy(&stream.data);
            prop_assert!(!text.contains("NaN") && !text.contains("inf"), "{text}");
            prop_assert!(stream.data.len() < most, "{} bytes", stream.data.len());
            prop_assert!(lexes_cleanly(&stream.data), "{text}");
        }
        Ok(())
    });
    if let Err(failure) = result {
        panic!("{failure}");
    }
}
