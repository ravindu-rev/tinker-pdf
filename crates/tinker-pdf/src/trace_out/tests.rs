//! The trace of a page, read back, held to the calls that its display list keeps.

use std::collections::HashSet;

use tinker_pdf_content::{
    ColorantTints, Event, EventKind, GraphicsState, MarkedScope, TextRenderMode,
};

use super::*;
use crate::Document;

#[path = "../../tests/trace_support/mod.rs"]
mod trace_support;
use trace_support::{calls, read, Element};

fn stream(entries: &str, data: impl AsRef<[u8]>) -> Vec<u8> {
    let data = data.as_ref();
    let mut out = format!("<< {entries} /Length {} >>\nstream\n", data.len()).into_bytes();
    out.extend_from_slice(data);
    out.extend_from_slice(b"\nendstream");
    out
}

/// A document of one page of 200 by 200 points turned by `rotation`, whose content
/// is `content` in the resources of [`resources`], with `annotations` on it, which
/// are the objects from 30 on.
fn document(content: &[u8], rotation: u16, annotations: &[Vec<u8>]) -> Document {
    let mut objects: Vec<(usize, Vec<u8>)> = resources();
    let places: String = (30..)
        .take(annotations.len())
        .map(|n| format!("{n} 0 R "))
        .collect();
    objects.push((
        1,
        b"<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [6 0 R] \
          /D << /Name (all) /OFF [6 0 R] >> >> >>"
            .to_vec(),
    ));
    objects.push((2, b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>".to_vec()));
    objects.push((
        3,
        format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Rotate {rotation} \
         /Resources 4 0 R /Contents 5 0 R /Annots [{places}] >>"
        )
        .into_bytes(),
    ));
    objects.push((5, stream("", content)));
    objects.extend((30..).zip(annotations.iter().cloned()));
    objects.sort();
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut entries = String::new();
    for (number, body) in &objects {
        entries.push_str(&format!("{number} 1\n{:010} 00000 n \n", out.len()));
        out.extend_from_slice(format!("{number} 0 obj\n").as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    }
    let size = objects.last().map_or(0, |(number, _)| number + 1);
    let at = out.len();
    out.extend_from_slice(
        format!(
            "xref\n0 1\n0000000000 65535 f \n{entries}trailer\n<< /Size {size} /Root 1 0 R >>\n\
         startxref\n{at}\n%%EOF\n"
        )
        .as_bytes(),
    );
    Document::open(out).expect("it opens")
}

/// The page's resources, object 4, and the objects from 6 to 29 that they name.
fn resources() -> Vec<(usize, Vec<u8>)> {
    let face = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../tinker-pdf-font/data/liberation/LiberationSans-Regular.ttf"
    ))
    .expect("the face in the tree");
    let widths = " 600".repeat(95);
    let power = |from: f64, to: f64| {
        format!("<< /FunctionType 2 /Domain [0 1] /C0 [{from}] /C1 [{to}] /N 2.2 >>")
    };
    let (rise, fall) = (power(0.0, 1.0), power(0.9, 0.1));
    let everything = format!(
        "<< /LW 3 /LC 1 /LJ 2 /ML 4 /D [[2 1] 0.5] /RI /Perceptual /OP true /op false /OPM 1 \
         /Font [7 0 R 9] /BG2 {rise} /UCR2 {fall} /TR2 [{rise} {fall} {rise} {fall}] \
         /HT << /Type /Halftone /HalftoneType 5 /Default << /HalftoneType 1 /Frequency 60 \
         /Angle 45 /SpotFunction /Round /TransferFunction /Identity >> \
         /Cyan 12 0 R >> /HTO [1 2] /FL 0.5 /SM 0.1 /SA true /BM /Multiply /CA 0.5 /ca 0.25 \
         /AIS true /TK false /UseBlackPtComp /ON >>"
    );
    // A function of two pieces, so one that refers to others.
    let curve = format!(
        "<< /FunctionType 3 /Domain [0 1] /Bounds [0.5] /Encode [0 1 1 0] \
         /Functions [{rise} {fall}] >>"
    );
    vec![
        (
            4,
            format!(
                "<< /Font << /F1 7 0 R /T3 10 0 R >> \
                 /XObject << /Im 13 0 R /F#00#ff#3c#22 14 0 R /Group 15 0 R /Self 16 0 R >> \
                 /Shading << /Ramp 17 0 R >> /Pattern << /Dots 18 0 R >> \
                 /ColorSpace << /Sep [/Separation /Gold /DeviceCMYK << /FunctionType 2 \
                 /Domain [0 1] /C0 [0 0 0 0] /C1 [0 0.2 0.8 0.1] /N 1 >>] \
                 /Lab [/Lab << /WhitePoint [0.96 1 0.82] >>] >> \
                 /ExtGState << /All {everything} \
                 /Light << /SMask << /Type /Mask /S /Luminosity /G 19 0 R /BC [0.2 0.3 0.4] \
                 /TR {curve} >> >> \
                 /Opaque << /SMask << /Type /Mask /S /Alpha /G 20 0 R >> >> \
                 /None << /SMask /None >> >> \
                 /Properties << /Off 6 0 R /Files << /MCID 4 /MCAF [21 0 R] >> >> >>"
            )
            .into_bytes(),
        ),
        (6, b"<< /Type /OCG /Name (a layer & <more>) >>".to_vec()),
        (
            7,
            format!(
                "<< /Type /Font /Subtype /TrueType /BaseFont /LiberationSans \
                 /FirstChar 32 /LastChar 126 /Widths [{widths}] /FontDescriptor 8 0 R \
                 /Encoding /WinAnsiEncoding >>"
            )
            .into_bytes(),
        ),
        (
            8,
            b"<< /Type /FontDescriptor /FontName /LiberationSans /Flags 32 \
              /FontBBox [0 -200 1000 900] /ItalicAngle 0 /Ascent 900 /Descent -200 \
              /CapHeight 700 /StemV 80 /FontFile2 9 0 R >>"
                .to_vec(),
        ),
        (9, stream("", face)),
        (
            10,
            b"<< /Type /Font /Subtype /Type3 /FontBBox [0 0 10 10] /FontMatrix [0.1 0 0 0.1 0 0] \
              /FirstChar 120 /LastChar 120 /Widths [8] /CharProcs << /x 11 0 R >> \
              /Encoding << /Differences [120 /x] >> \
              /Resources << /XObject << /Own 13 0 R >> >> >>"
                .to_vec(),
        ),
        (
            11,
            stream(
                "",
                "8 0 d0 1 0 0 rg 0 0 7 7 re f q 3 0 0 3 2 2 cm /Own Do Q",
            ),
        ),
        (
            12,
            stream(
                "/Type /Halftone /HalftoneType 6 /Width 2 /Height 2",
                [0x00, 0x55, 0xaa, 0xff],
            ),
        ),
        (
            13,
            stream(
                "/Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceRGB \
                 /BitsPerComponent 8",
                [1, 2, 3],
            ),
        ),
        (
            14,
            stream(
                "/Type /XObject /Subtype /Form /BBox [0 0 50 50] /Matrix [1 0 0 1 7 9]",
                "/P BMC 1 1 20 20 re f EMC /Im Do",
            ),
        ),
        (
            15,
            stream(
                "/Type /XObject /Subtype /Form /BBox [0 0 90 90] \
                 /Group << /S /Transparency /I true /K true /CS /DeviceCMYK >>",
                "0.1 0.2 0.3 0.4 k 5 5 60 60 re f",
            ),
        ),
        (
            16,
            stream(
                "/Type /XObject /Subtype /Form /BBox [0 0 50 50] \
                 /Resources << /XObject << /Self 16 0 R >> >>",
                "2 2 3 3 re f /Self Do",
            ),
        ),
        (
            17,
            b"<< /ShadingType 2 /ColorSpace /DeviceGray /Coords [0 0 200 0] \
              /Function << /FunctionType 2 /Domain [0 1] /C0 [0] /C1 [1] /N 1 >> >>"
                .to_vec(),
        ),
        (
            18,
            stream(
                "/PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 5 5] /XStep 5 /YStep 5 \
                 /Resources << >>",
                "0 0 2 2 re f",
            ),
        ),
        (
            19,
            stream(
                "/Type /XObject /Subtype /Form /BBox [10 10 150 150] /Matrix [0.5 0 0 0.5 3 4] \
                 /Group << /S /Transparency /CS /DeviceRGB >> \
                 /Resources << /ExtGState << /Within << /SMask << /Type /Mask /S /Alpha \
                 /G 20 0 R >> >> >> >>",
                "/Within gs 0.5 g 0 0 99 99 re f",
            ),
        ),
        (
            20,
            stream(
                "/Type /XObject /Subtype /Form /BBox [0 0 100 100] /Group << /S /Transparency >>",
                "0 0 m 90 0 l 45 90 l f",
            ),
        ),
        (21, b"<< /Type /Filespec /F (a file) >>".to_vec()),
    ]
}

/// What a page says to its device in every way but those that a budget ends in.
const CONTENT: &[u8] = b"/Span << /MCID 3 /ActualText (a\\\\<b&\"'>\t\r) \
      /Alt <FEFF0000000AFFFED83DDE00> /Lang (en-GB) /E (at large) >> BDC \
      BT /F1 12 Tf 2 Tw 0.5 Tc 90 Tz 14 TL 10 180 Td (a b) Tj 3 Ts (c) Tj 0 Ts T* 1 Tr (d) Tj \
      2 Tr (e) Tj 3 Tr (f) Tj ET EMC /AF /Files BDC EMC /Artifact BMC EMC \
      /OC /Off BDC 0 0 9 9 re f /Group Do EMC \
      q 1 0 0 1 3 4 cm 2 w 1 J 1 j 3 M [3 1.5] 0.25 d 10 10 m 20 30 40 30 50 10 c h B* Q \
      q 2 J 2 j 20 20 60 60 re W* n /Sep cs 0.4 scn 0.1 0.2 0.3 0.4 K 0 0 200 200 re b Q \
      q /Lab cs 50 20 -30 sc 0.123 0.456 0.789 RG 1 1 5 5 re B Q \
      q /Pattern cs /Dots scn 0 0 30 30 re f /Pattern CS /Dots SCN 5 w 0 0 m 30 30 l S Q \
      q /All gs 0 0 40 40 re f BT 5 50 Td (g) Tj ET Q \
      q 2 0 0 2 0 0 cm /Light gs 10 10 50 50 re f /Opaque gs 0 0 9 9 re f /None gs Q \
      /F#00#ff#3c#22 Do /Group Do /Self Do q 30 0 0 30 100 100 cm /Im Do Q \
      q 9 0 0 9 1 1 cm BI /W 2 /H 1 /CS /G /BPC 8 /Odd (\xfe\x00<) ID \x00\xff EI Q \
      q 50 50 20 20 re W n /Ramp sh Q BT /T3 10 Tf 20 20 Td (x) Tj ET \
      q BT 7 Tr /F1 30 Tf 20 40 Td (Cl) Tj 4 Tr (i) Tj 5 Tr (p) Tj 6 Tr (s) Tj ET \
      0 0 200 200 re f Q 300 300 10 10 re f";

/// Every call the list holds, with the annotation whose appearance made it.
fn held(list: &DisplayList) -> Vec<(Option<usize>, Event)> {
    let own = list.content().iter().map(|event| (None, event.clone()));
    let annotations = list.annotation_layers().iter().flat_map(|annotation| {
        let events = annotation.plain().map_or(&[][..], |kept| &kept.events);
        let of = Some(annotation.index);
        events.iter().map(move |event| (of, event.clone()))
    });
    own.chain(annotations).collect()
}

/// The element of the page in a trace of one.
fn page_of(trace: &str) -> Element {
    let mut root = read(trace);
    assert_eq!(root.name, "trace");
    assert_eq!(root.attr("format"), Some("tinker-pdf/trace"));
    assert_eq!(root.attr("version"), Some("1"));
    assert_eq!(root.children.len(), 1);
    root.children.remove(0)
}

#[track_caller]
fn same(traced: &[(Option<usize>, Event)], held: &[(Option<usize>, Event)]) {
    for (at, (traced, held)) in traced.iter().zip(held).enumerate() {
        assert_eq!(traced, held, "call {at}");
    }
    assert_eq!(traced.len(), held.len(), "and no more of either");
}

/// **What a trace says is what the page's list holds**, each call with every
/// parameter and the state it was made in, whichever of the two it is made from.
#[test]
fn a_trace_read_back_is_the_calls_that_its_list_holds() {
    let square = stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 20 20] /Resources << /Font << /F1 7 0 R >> >>",
        "0 0 1 RG 1 1 18 18 re S BT /F1 9 Tf 3 3 Td (An) Tj ET",
    );
    let annotations = [
        b"<< /Type /Annot /Subtype /Square /Rect [20 20 60 40] /F 4 /AP << /N 32 0 R >> >>"
            .to_vec(),
        b"<< /Type /Annot /Subtype /Square /Rect [9 9 19 19] /F 4 /OC 6 0 R /AP << /N 32 0 R >> >>"
            .to_vec(),
        square,
    ];
    let document = document(CONTENT, 0, &annotations[..]);
    let page = document.page(0).expect("a page");
    let list = page.display_list();
    assert!(list.is_retained());
    let trace = list.trace(&TraceOptions::default());
    assert_eq!(
        page.trace(&TraceOptions::default()),
        trace,
        "from its content"
    );
    let (traced, held) = (calls(&page_of(&trace)), held(&list));
    same(&traced, &held);

    let kinds: HashSet<EventKind> = held.iter().map(|(_, event)| event.kind()).collect();
    for kind in [
        EventKind::BeginText,
        EventKind::ShowGlyph,
        EventKind::EndText,
        EventKind::FillPath,
        EventKind::StrokePath,
        EventKind::ClipPath,
        EventKind::SaveState,
        EventKind::RestoreState,
        EventKind::DrawImage,
        EventKind::DrawShading,
        EventKind::BeginMarkedContent,
        EventKind::EndMarkedContent,
        EventKind::BeginForm,
        EventKind::EndForm,
        EventKind::BeginType3Glyph,
        EventKind::EndType3Glyph,
        EventKind::BeginGroup,
        EventKind::EndGroup,
        EventKind::BeginSoftMask,
        EventKind::EndSoftMask,
        EventKind::ClearSoftMask,
        EventKind::RecursionRefused,
    ] {
        assert!(kinds.contains(&kind), "the page makes a call of {kind:?}");
    }
    // And what the calls are of: a function as a mask's `/TR`, a space moved on by
    // `Tw`, a state under a mask, and one that refers to all it can.
    let any = |is: &dyn Fn(&Event) -> bool| held.iter().any(|(_, event)| is(event));
    let state = |is: fn(&GraphicsState) -> bool| any(&|event| event.state().is_some_and(is));
    assert!(any(&|event| matches!(
        event,
        Event::BeginSoftMask { mask, .. } if mask.transfer_function.is_some()
    )));
    assert!(any(&|event| event
        .glyph()
        .is_some_and(|glyph| glyph.word_spaced)));
    assert!(any(&|event| event
        .glyph()
        .is_some_and(|glyph| glyph.baseline.is_some())));
    assert!(state(|state| state.soft_masked));
    assert!(state(|state| state.fill_source.is_some()));
    let of_everything = |state: &GraphicsState| {
        let stored = state.stored_parameters();
        stored.halftone.is_some()
            && stored.black_generation.is_some()
            && stored.undercolor_removal.is_some()
            && stored.transfer.is_some()
            && stored.halftone_origin.is_some()
    };
    assert!(state(of_everything));
}

/// What no page of these says is read back as well: what a budget ends in, a colour
/// by its colorants, numbers that are none, and every mode that a state can be in.
#[test]
fn what_a_page_seldom_says_is_read_back_too() {
    let initial = GraphicsState::new(Matrix::IDENTITY);
    let odd = Matrix {
        a: -0.0,
        b: f64::MIN_POSITIVE,
        c: 1e300,
        d: 0.1 + 0.2,
        e: f64::INFINITY,
        f: f64::NEG_INFINITY,
    };
    let mut events: Vec<Event> = vec![
        Event::GroupBudgetSpent,
        Event::NestedBudgetSpent,
        Event::DepthRefused,
        Event::RecursionRefused,
        Event::BeginMarkedContent(MarkedScope {
            tag: vec![0, b'\\', 0xc3, 0xa9, 0xff, b'&', b'<', b'\n'],
            visible: false,
            hidden_layer: Some("\u{1}\u{ffff}\u{10ffff}\\u{1}".to_owned()),
            props: Some(MarkedProps::default()),
        }),
        Event::EndMarkedContent,
    ];
    let path = vec![
        PathSegment::MoveTo {
            x: -0.0,
            y: f64::INFINITY,
        },
        PathSegment::LineTo { x: 1e-9, y: -7.5 },
        PathSegment::Close,
    ];
    let mut fill = |change: &dyn Fn(&mut GraphicsState)| {
        let mut state = initial.clone();
        change(&mut state);
        events.push(Event::FillPath {
            path: path.clone(),
            even_odd: true,
            state: Some(Box::new(state)),
        });
    };
    fill(&|state| state.ctm = odd);
    fill(&|state| state.pattern_space = odd);
    fill(&|state| state.line_width = -0.0);
    fill(&|state| state.fill_and_stroke = true);
    fill(&|state| {
        let ink = [0, 1, 128, 255];
        state.fill_ink = Some(ink);
        state.fill_colorants = Some(Arc::new(ColorantTints::device_cmyk(ink)));
        state.stroke_colorants = Some(Arc::new(ColorantTints {
            alternate: Some([4, 3, 2, 1]),
            ..ColorantTints::device_cmyk_components([0.001, 0.5, 0.0, 1.0])
        }));
        state.fill_family = ColorFamily::Cmyk;
        state.stroke_family = ColorFamily::Other;
    });
    for mode in [
        BlendMode::Multiply,
        BlendMode::Screen,
        BlendMode::Overlay,
        BlendMode::Darken,
        BlendMode::Lighten,
        BlendMode::ColorDodge,
        BlendMode::ColorBurn,
        BlendMode::HardLight,
        BlendMode::SoftLight,
        BlendMode::Difference,
        BlendMode::Exclusion,
        BlendMode::Hue,
        BlendMode::Saturation,
        BlendMode::Color,
        BlendMode::Luminosity,
    ] {
        fill(&|state| state.blend = mode);
    }
    for mode in [
        TextRenderMode::Stroke,
        TextRenderMode::FillStroke,
        TextRenderMode::Invisible,
        TextRenderMode::FillClip,
        TextRenderMode::StrokeClip,
        TextRenderMode::FillStrokeClip,
        TextRenderMode::Clip,
        TextRenderMode::Fill,
    ] {
        fill(&|state| state.text.render_mode = mode);
    }

    let document = document(b"", 0, &[]);
    let page = document.page(0).expect("a page");
    let resources = PageResources::new(&page.doc, &page.inner, page.fonts.as_ref());
    let options = TraceOptions::default();
    let mut writer = TraceWriter::new(options, Vec::new());
    let element = writer.element(&page, |options, out| {
        let mut tracer = Tracer::new(&resources, &page, options, out);
        replay(&events, &mut tracer);
        tracer.failed.map_or(Ok(()), Err)
    });
    element.expect("memory takes it");
    let trace = writer.finish().expect("memory takes it");
    let trace = String::from_utf8(trace).expect("text");
    let traced = calls(&page_of(&trace));
    let held: Vec<(Option<usize>, Event)> = events.into_iter().map(|event| (None, event)).collect();
    // Equal numbers are not always the same one.
    assert!(
        trace.contains(" ctm=\"-0 2.2250738585072014e-308 1e300 0.30000000000000004 INF -INF\"")
    );
    assert!(trace.contains(" line-width=\"-0\""));
    same(&traced, &held);
}

/// The boxes of a page's calls come to the box that its analysis has of its marks,
/// and each is what its call paints by itself: nothing where a layer hides it, where
/// it is a mask's or where it is off the page.
#[test]
fn a_call_has_the_box_of_what_it_paints() {
    let content = b"10 10 30 20 re f /OC /Off BDC 50 50 9 9 re f EMC \
          q 20 20 60 60 re W n 0 0 200 200 re f Q 190 190 30 30 re f 300 0 9 9 re f \
          q /Opaque gs 0 0 200 200 re f Q";
    let document = document(content, 0, &[]);
    let page = document.page(0).expect("a page");
    let traced = page_of(&page.trace(&TraceOptions::default()));
    let boxes: Vec<(&str, Option<Vec<f64>>)> = traced
        .children
        .iter()
        .filter(|call| call.name.ends_with("-path"))
        .map(|call| (call.name.as_str(), call.reals("bounds")))
        .collect();
    let expected = [
        ("fill-path", Some(vec![10.0, 10.0, 40.0, 30.0])),
        ("fill-path", None),
        ("clip-path", Some(vec![20.0, 20.0, 80.0, 80.0])),
        ("fill-path", Some(vec![20.0, 20.0, 80.0, 80.0])),
        ("fill-path", Some(vec![190.0, 190.0, 200.0, 200.0])),
        ("fill-path", None),
        // The mask's own: its box, and what draws it.
        ("clip-path", Some(vec![0.0, 0.0, 100.0, 100.0])),
        ("fill-path", None),
        ("fill-path", Some(vec![0.0, 0.0, 100.0, 100.0])),
    ];
    assert_eq!(boxes, expected);
    let marks = page.analysis(&crate::RenderOptions::default()).marks;
    assert_eq!(marks.expect("it draws").points, (0.0, 0.0, 200.0, 200.0));
}

/// A log of what is drawn has the calls that paint and clip and no other, and each
/// says what the switches add; a glyph's detail is its place in its program and the
/// outline that a render fills.
#[test]
fn a_trace_without_parameters_is_a_log() {
    let document = document(
        b"q 0 0 100 100 re W n BT /F1 20 Tf 10 10 Td (Ab) Tj ET /Im Do /Ramp sh Q",
        0,
        &[],
    );
    let page = document.page(0).expect("a page");
    let log = TraceOptions {
        parameters: false,
        ..TraceOptions::default()
    };
    let names = |options: &TraceOptions| -> Vec<(String, Vec<String>)> {
        let page = page_of(&page.trace(options));
        let named = page.children.into_iter().map(|call| {
            let own = call.attributes.into_iter().map(|(name, _)| name);
            (call.name, own.collect())
        });
        named.collect()
    };
    let of = |name: &str, own: &[&str]| {
        let own = own.iter().map(|name| (*name).to_owned()).collect();
        (name.to_owned(), own)
    };
    let glyph = ["code", "text", "font", "bounds"];
    assert_eq!(
        names(&log),
        [
            of("clip-path", &["bounds"]),
            of("glyph", &glyph),
            of("glyph", &glyph),
            of("draw-image", &["name", "bounds"]),
            of("draw-shading", &["name", "bounds"]),
        ]
    );
    let glyphs = TraceOptions {
        bounds: false,
        glyphs: true,
        ..log
    };
    let traced = page_of(&page.trace(&glyphs));
    let glyph = &traced.children[1];
    assert_eq!(glyph.attr("text"), Some("A"));
    // Liberation Sans has its capital A as its 36th glyph.
    assert_eq!(glyph.attr("glyph-id"), Some("36"));
    let outline = glyph.path("outline");
    let first = outline.first().expect("it has an outline");
    assert!(matches!(first, PathSegment::MoveTo { x, y } if *x > 10.0 && *y >= 10.0));
    assert_eq!(glyph.attr("bounds"), None);
}

/// An annotation that is placed at render time is traced where a render of the page
/// at its own size places it, from a list as from the content.
#[test]
fn a_placed_annotation_is_traced_where_a_render_draws_it() {
    let look = stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 20 20]",
        "0 0 20 20 re f",
    );
    // `/NoRotate`, on a page that is turned.
    let note = b"<< /Type /Annot /Subtype /Text /Rect [100 100 120 120] /F 20 \
                 /AP << /N 31 0 R >> >>";
    let document = document(b"", 90, &[note.to_vec(), look]);
    let page = document.page(0).expect("a page");
    let trace = page.trace(&TraceOptions::default());
    assert_eq!(page.display_list().trace(&TraceOptions::default()), trace);
    let traced = page_of(&trace);
    let fill = traced.children.iter().find(|call| call.name == "fill-path");
    // Its upper left corner stays where it is, and it stands upright on the page as
    // that is shown.
    let bounds = fill.expect("it is drawn").reals("bounds");
    assert_eq!(bounds, Some(vec![100.0, 120.0, 120.0, 140.0]));
    let without = TraceOptions {
        annotations: false,
        ..TraceOptions::default()
    };
    assert!(page_of(&page.trace(&without)).children.is_empty());
}

/// A writer that takes no more ends the trace with what it gave.
#[test]
fn a_writer_that_fails_ends_the_trace() {
    struct Full(usize);
    impl Write for Full {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if self.0 < bytes.len() {
                return Err(io::Error::other("full"));
            }
            self.0 -= bytes.len();
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let document = document(CONTENT, 0, &[]);
    let page = document.page(0).expect("a page");
    for room in [0, 200, 4_000] {
        let mut writer = TraceWriter::new(TraceOptions::default(), Full(room));
        let error = writer.page(&page).expect_err("there is no room for it");
        assert_eq!(error.to_string(), "full", "with room for {room}");
    }
}

/// Each call goes to the writer as it is made and by itself, so what is held is one
/// of them, however many a page makes.
#[test]
fn a_trace_is_written_a_call_at_a_time() {
    #[derive(Default)]
    struct Parts {
        most: usize,
        all: usize,
    }
    impl Write for Parts {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            assert!(bytes.iter().filter(|byte| **byte == b'\n').count() <= 2);
            self.most = self.most.max(bytes.len());
            self.all += bytes.len();
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let content: String = (0..3_000)
        .map(|i| format!("0.{:03} g {} 5 9 9 re f\n", i % 1_000, i % 190))
        .collect();
    let document = document(content.as_bytes(), 0, &[]);
    let page = document.page(0).expect("a page");
    let mut writer = TraceWriter::new(TraceOptions::default(), Parts::default());
    writer.page(&page).expect("it takes it");
    writer.list(&page.display_list()).expect("it takes it");
    let Parts { most, all } = writer.finish().expect("it takes it");
    assert!(all > 500_000 && most < 500, "{most} of {all} bytes at once");
}

/// Several pages are one document, and none is one too.
#[test]
fn pages_are_traced_one_after_another() {
    let mut writer = TraceWriter::new(TraceOptions::default(), Vec::new());
    let document = document(b"0 0 9 9 re f", 270, &[]);
    let page = document.page(0).expect("a page");
    writer.page(&page).expect("memory takes it");
    writer.list(&page.display_list()).expect("memory takes it");
    let trace = String::from_utf8(writer.finish().expect("it ends")).expect("text");
    let root = read(&trace);
    assert_eq!(root.children.len(), 2);
    for page in &root.children {
        assert_eq!(page.name, "page");
        assert_eq!(page.attr("index"), Some("0"));
        assert_eq!(page.attr("rotation"), Some("270"));
        assert_eq!(page.reals("box"), Some(vec![0.0, 0.0, 200.0, 200.0]));
        assert_eq!(calls(page).len(), 1);
    }
    let empty = TraceWriter::new(TraceOptions::default(), Vec::new()).finish();
    let empty = String::from_utf8(empty.expect("it ends")).expect("text");
    assert!(read(&empty).children.is_empty());
}

fn written(put: impl FnOnce(&mut String)) -> String {
    let mut out = String::new();
    put(&mut out);
    out
}

/// A number reads back as itself, to the bit, and is written no longer than it has
/// to be.
#[test]
fn a_number_is_the_shortest_that_reads_back() {
    for (value, expected) in [
        (0.0, "0"),
        (-0.0, "-0"),
        (1.0, "1"),
        (0.1, "0.1"),
        (0.1 + 0.2, "0.30000000000000004"),
        (1e300, "1e300"),
        (5e-324, "5e-324"),
        (-12.5, "-12.5"),
        (f64::NAN, "NaN"),
        (f64::INFINITY, "INF"),
        (f64::NEG_INFINITY, "-INF"),
    ] {
        let text = written(|out| put_number(out, value));
        assert_eq!(text, expected);
        if value.is_finite() {
            let read: f64 = text.parse().expect("a number");
            assert_eq!(read.to_bits(), value.to_bits());
        }
    }
}

/// What markup is made of, what XML can't hold and bytes of no character are each
/// written so that they are read back and are nothing else.
#[test]
fn text_is_never_markup() {
    let bytes = b"a<b>&\"'\\\t\r\n\x00\x1f\xc3\xa9\xff\xed\xa0\x80";
    let escaped = written(|out| text(out, bytes));
    assert_eq!(
        escaped,
        "a&lt;b&gt;&amp;&quot;'\\\\&#9;&#13;&#10;\\u{0}\\u{1f}\u{e9}\\xff\\xed\\xa0\\x80"
    );
    let own = format!("<a b=\"{escaped}\">{escaped}</a>");
    let own = read(&own);
    assert_eq!(trace_support::bytes_of(own.attr("b").expect("it")), bytes);
    assert_eq!(trace_support::bytes_of(&own.text), bytes);
}
