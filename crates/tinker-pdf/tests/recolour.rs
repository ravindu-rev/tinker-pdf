//! ED-06a: a document recoloured to one device space.
//!
//! The fixtures paint whole pixels in one opaque paint each, so that a page and its
//! recolouring are the same picture to the byte once each pixel of the first is
//! converted by the relations of the device spaces, which are written out here again
//! over the bytes a page is drawn in ([`converted`]).

use proptest::prelude::*;
use tinker_pdf::recolour::{
    self, ColourLeft, DeviceSpace, RecolourOptions, RecolourReport, WhyLeft,
};
use tinker_pdf::{
    Bitmap, Document, DocumentEditor, ImageSamples, ImageSpace, ObjRef, RenderOptions, WriteOptions,
};
use tinker_pdf_content::filter::Operations;
use tinker_pdf_content::Token;
use tinker_pdf_cos::write::write_object;
use tinker_pdf_cos::{Object, Resolve};
use tinker_pdf_filters::{
    ccitt_g4_encode, jpeg_encode, jpx_encode, zlib_compress, CcittSource, JpegOptions, JpegSource,
    JpegSourceColour, JpxColour, JpxOptions, JpxSource,
};

mod render_support;
mod written_support;
use render_support::{ink, raw_pdf, raw_stream, twelve_bit_jpeg};
use written_support::rewritten;

const TARGETS: [DeviceSpace; 3] = [DeviceSpace::Gray, DeviceSpace::Rgb, DeviceSpace::Cmyk];

fn at(num: u32) -> ObjRef {
    ObjRef::new(num, 0)
}

/// A document of one page, 200 points a side, whose resources are `resources` and whose
/// content, object 4, is `content`; `more` are its objects from 5 on.
fn document(resources: &str, content: &str, more: &[Vec<u8>]) -> Vec<u8> {
    with_entries(&format!("/Resources << {resources} >>"), content, more)
}

/// The same of a page that states `entries`.
fn with_entries(entries: &str, content: &str, more: &[Vec<u8>]) -> Vec<u8> {
    with_bytes(entries, content.as_bytes(), more)
}

fn with_bytes(entries: &str, content: &[u8], more: &[Vec<u8>]) -> Vec<u8> {
    let page = format!("<< /Type /Page /Parent 2 0 R /Contents 4 0 R {entries} >>");
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] /MediaBox [0 0 200 200] >>".to_vec(),
        page.into_bytes(),
        raw_stream("", content),
    ];
    objects.extend_from_slice(more);
    raw_pdf(&objects)
}

/// A form of the size of the page.
fn form(entries: &str, content: &str) -> Vec<u8> {
    let entries = format!("/Subtype /Form /BBox [0 0 200 200] {entries}");
    raw_stream(&entries, content.as_bytes())
}

/// The cell of a tiling pattern, ten points a side.
fn cell(paint: u32, entries: &str, content: &str) -> Vec<u8> {
    let entries = format!(
        "/PatternType 1 /PaintType {paint} /TilingType 1 /BBox [0 0 10 10] /XStep 10 /YStep 10 \
         {entries}"
    );
    raw_stream(&entries, content.as_bytes())
}

/// A Type 3 font of one glyph for each of `procedures`, objects `first` and on, shown by
/// the letters from `a` in cells of ten points a side; `entries` beside.
fn type_3(first: usize, procedures: usize, entries: &str) -> Vec<u8> {
    let letters = ('a'..='z').take(procedures);
    let named = |(at, letter): (usize, char)| format!("/{letter} {} 0 R ", first + at);
    let named: String = letters.clone().enumerate().map(named).collect();
    let shown: String = letters.map(|letter| format!("/{letter} ")).collect();
    let last = 96 + procedures;
    let widths = "10 ".repeat(procedures);
    format!(
        "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 10 10] /FontMatrix [1 0 0 1 0 0] \
         /CharProcs << {named}>> /Encoding << /Differences [97 {shown}] >> /FirstChar 97 \
         /LastChar {last} /Widths [{widths}] {entries} >>"
    )
    .into_bytes()
}

fn renders(document: &Document) -> Vec<Bitmap> {
    let pages = 0..document.page_count();
    let page = |index| document.page(index).expect("a page");
    pages
        .map(|index| page(index).render(&RenderOptions::default()))
        .collect()
}

/// Each pixel of `picture` as the relations of the device spaces have it in `to` (8.6.4):
/// its grey is three tenths of its red, 59 hundredths of its green and eleven of its
/// blue, to the nearest level, and in light or in inks it is the colour it was.
fn converted(picture: &Bitmap, to: DeviceSpace) -> Vec<u8> {
    let grey = |pixel: &[u8]| {
        let [red, green, blue] = [pixel[0], pixel[1], pixel[2]].map(u32::from);
        let grey = (30 * red + 59 * green + 11 * blue + 50) / 100;
        [u8::try_from(grey).expect("a grey"); 3]
    };
    match to {
        DeviceSpace::Gray => picture.data.chunks_exact(3).flat_map(grey).collect(),
        DeviceSpace::Rgb | DeviceSpace::Cmyk => picture.data.clone(),
    }
}

/// The first pixel of `after` that is not that of `before` converted to `to`.
fn first_other(before: &Bitmap, after: &Bitmap, to: DeviceSpace) -> Option<String> {
    let wanted = converted(before, to);
    let mut pixels = wanted.chunks_exact(3).zip(after.data.chunks_exact(3));
    let pixel = pixels.position(|(wanted, found)| wanted != found)?;
    let (x, y) = (pixel % after.width as usize, pixel / after.width as usize);
    let of = |data: &[u8]| data[3 * pixel..][..3].to_vec();
    let [was, wanted, found] = [&before.data, &wanted, &after.data].map(|data| of(data));
    Some(format!(
        "at {x}, {y} {was:?} is {found:?} and not {wanted:?}"
    ))
}

/// `input` recoloured to `to`: what a save of it opens as, and the report.
fn recoloured(what: &str, input: &[u8], to: DeviceSpace) -> (Document, RecolourReport) {
    let document = Document::open(input.to_vec()).expect("it opens");
    let mut editor = document.editor();
    let report = recolour::apply(&mut editor, &RecolourOptions::to(to)).expect("it recolours");
    (saved(what, input, &editor), report)
}

fn saved(what: &str, input: &[u8], editor: &DocumentEditor) -> Document {
    let saved = editor.save(&WriteOptions {
        garbage_collect: true,
        ..WriteOptions::default()
    });
    let handed = written_support::Handed::from(saved).with_copies(editor.copies());
    rewritten(what, input, handed)
}

/// The recolouring of `input` to `to`, which draws what `input` did converted pixel by
/// pixel, and is not changed by another.
#[track_caller]
fn converts(what: &str, input: &[u8], to: DeviceSpace) -> (Document, RecolourReport) {
    let what = format!("{what} to {to:?}");
    let before = Document::open(input.to_vec()).expect("it opens");
    let (after, report) = recoloured(&what, input, to);
    let pictures = renders(&before).into_iter().zip(renders(&after));
    for (page, (before, after)) in pictures.enumerate() {
        assert!(ink(&before) > 100, "{what}: page {page} draws something");
        assert_eq!(
            first_other(&before, &after, to),
            None,
            "{what}: page {page}"
        );
    }
    let mut editor = after.editor();
    let again = recolour::apply(&mut editor, &RecolourOptions::to(to)).expect("it recolours");
    let nothing = RecolourReport {
        left: again.left.clone(),
        ..RecolourReport::default()
    };
    assert_eq!(again, nothing, "{what}: it is recoloured once");
    (after, report)
}

/// The content of the stream `num` of `document`, as [`words`].
fn content(document: &Document, num: u32) -> String {
    let bytes = document.cos().stream_decoded(at(num));
    words(&bytes.expect("it decodes"))
}

/// `content` with a space between any two of its words.
fn words(content: &[u8]) -> String {
    let content = String::from_utf8_lossy(content);
    let words: Vec<&str> = content.split_ascii_whitespace().collect();
    words.join(" ")
}

/// Holds the content of the stream `num` to stating every colour in `to`: by the operators
/// of that space, or by as many components as it has.
#[track_caller]
fn is_stated_in(document: &Document, num: u32, to: DeviceSpace) {
    let content = content(document, num);
    let mut operations = Operations::new(content.as_bytes());
    while let Some(operation) = operations.next_operation() {
        let numbers = operation.operands.iter();
        let numbers = numbers.filter(|operand| matches!(operand, Token::Number(_)));
        let components = match operation.operator {
            b"" => break,
            b"g" | b"G" => 1,
            b"rg" | b"RG" => 3,
            b"k" | b"K" => 4,
            b"sc" | b"SC" | b"scn" | b"SCN" => numbers.count(),
            _ => continue,
        };
        let wanted = match to {
            DeviceSpace::Gray => 1,
            DeviceSpace::Rgb => 3,
            DeviceSpace::Cmyk => 4,
        };
        assert!(
            [0, wanted].contains(&components),
            "{num} 0 R to {to:?}: {content}"
        );
    }
}

/// Every colour of a grid: what states it before a path is filled, and stroked.
fn stated(fill: bool) -> Vec<String> {
    let device = [
        "0 g",
        ".2 g",
        "1 g",
        ".1 .2 .3 rg",
        "1 0 0 rg",
        "0 1 0 rg",
        "0 0 1 rg",
        ".5 .999 .001 rg",
        "1.5 -1 .25 rg",
        ".1 .2 .3 .4 k",
        "1 0 0 0 k",
        "0 1 0 0 k",
        "0 0 1 0 k",
        "0 0 0 1 k",
        ".5 .25 .75 .125 k",
        "/DeviceGray cs .7 sc",
        "/DeviceGray cs",
        "/DeviceRGB cs .3 .6 .9 scn",
        "/DeviceRGB cs",
        "/DeviceCMYK cs .3 .6 .9 .1 sc",
        "/DeviceCMYK cs",
        // By their number, of what no space was selected for.
        ".9 .8 .2 rg .2 .8 .9 sc",
        "/Named cs .9 .7 .1 scn",
        "/Named cs",
    ];
    let stroked = |stated: &&str| {
        let operator = |word: &str| match word {
            "g" | "rg" | "k" | "cs" | "sc" | "scn" => word.to_uppercase(),
            _ => word.to_owned(),
        };
        stated
            .split(' ')
            .map(operator)
            .collect::<Vec<_>>()
            .join(" ")
    };
    match fill {
        true => device.map(str::to_owned).to_vec(),
        false => device.iter().map(stroked).collect(),
    }
}

/// Each colour of [`stated`] in a square of its own, eight points wide in a row up from
/// `up`, filled, and below it stroked eight points wide too.
fn grid(up: u32) -> String {
    let row = |fill: bool, up: u32| {
        let cells = (0..).zip(stated(fill)).map(move |(at, stated)| {
            let left = 4 + 8 * at;
            match fill {
                true => format!("{stated} {left} {up} 8 8 re f "),
                false => {
                    let middle = up + 4;
                    format!("{stated} {left} {middle} m {} {middle} l S ", left + 8)
                }
            }
        });
        cells.collect::<String>()
    };
    format!("8 w {}{}", row(true, up + 8), row(false, up))
}

/// ED-06a.1's exit test: what each of the operators of a device space paints, on the page
/// and in all that a page draws, is what it painted converted pixel by pixel; and no
/// operator is left that states a colour in another space.
#[test]
fn operators_convert_by_the_device_formulas() {
    let named = "/ColorSpace << /Named /DeviceRGB /Under [/Pattern /DeviceCMYK] >>";
    let resources = format!(
        "{named} /XObject << /Form 5 0 R >> /Pattern << /Cell 6 0 R /Shape 7 0 R >> \
         /Font << /T3 8 0 R >> /ExtGState << /Mask << /SMask << /S /Luminosity /G 11 0 R >> >> >>"
    );
    let patterns = "/Pattern cs /Cell scn 4 60 60 20 re f /Under cs .2 .9 .1 0 /Shape scn \
        74 60 60 20 re f .9 .1 .2 .1 /Shape scn 144 60 40 20 re f /Pattern cs /Cell scn \
        /Under CS .9 .1 .2 .1 /Shape SCN 10 w 4 95 m 184 95 l S";
    let text = ".7 .2 .1 rg BT /T3 1 Tf 4 105 Td (ab) Tj .1 .2 .9 rg (ab) Tj ET";
    let masked = "q /Mask gs .1 .8 .3 rg 4 125 180 20 re f Q";
    let page = format!(
        "{} q 1 0 0 1 0 20 cm /Form Do Q {patterns} {text} {masked}",
        grid(4)
    );
    let group = "/Group << /S /Transparency /CS /DeviceRGB >>";
    let more = [
        form(&format!("/Resources << {named} >>"), &grid(16)),
        cell(
            1,
            "/Resources << >>",
            "1 .5 0 rg 0 0 5 10 re f 0 .5 1 rg 5 0 5 5 re f",
        ),
        cell(2, "/Resources << >>", "0 0 5 5 re 5 5 5 5 re f"),
        type_3(9, 2, "/Resources << >>"),
        raw_stream(
            "",
            b"10 0 d0 .1 .9 .5 rg 0 0 5 10 re f .9 .5 0 0 k 5 0 5 5 re f",
        ),
        raw_stream("", b"10 0 0 0 10 10 d1 1 0 0 rg 0 0 5 10 re f"),
        form(
            group,
            "1 1 1 rg 4 125 90 20 re f 0 0 0 0 k 100 125 40 20 re f",
        ),
        b"<< /Type /Annot /Subtype /Stamp /Rect [0 150 200 200] /AP << /N 13 0 R >> >>".to_vec(),
        raw_stream(
            &format!("/Subtype /Form /BBox [0 0 200 50] /Resources << {named} >>"),
            grid(4).as_bytes(),
        ),
    ];
    let entries = format!("/Resources << {resources} >> /Annots [12 0 R]");
    let input = with_entries(&entries, &page, &more);
    for to in TARGETS {
        let (after, report) = converts("the operators", &input, to);
        assert_eq!(report.left, [], "{to:?}");
        for stream in [4, 5, 6, 7, 9, 10, 11, 13] {
            is_stated_in(&after, stream, to);
        }
    }
}

/// What an operator comes to, to the letter: the fewest decimals that are drawn alike.
#[test]
fn a_colour_is_stated_in_few_decimals() {
    let page = |stated: &str| document("", &format!("{stated} 0 0 90 90 re b"), &[]);
    for (stated, gray, rgb, cmyk) in [
        (
            ".1 .2 .3 rg",
            ".181 g",
            ".1 .2 .3 rg",
            ".66666 .33334 0 .7 k",
        ),
        ("0 .5 1 0 K", ".595 G", "1 .5 0 RG", "0 .5 1 0 K"),
        (".2 g", ".2 g", ".2 .2 .2 rg", "0 0 0 .8 k"),
        ("1 0 0 rg", ".3 g", "1 0 0 rg", "0 1 1 0 k"),
        ("0 0 0 0 K", "1 G", "1 1 1 RG", "0 0 0 0 K"),
    ] {
        for (to, wanted) in TARGETS.into_iter().zip([gray, rgb, cmyk]) {
            let (after, _) = recoloured(stated, &page(stated), to);
            let content = format!(" {}", content(&after, 4)).replace(" 0.", " .");
            assert_eq!(content, format!(" {wanted} 0 0 90 90 re b"), "{stated}");
        }
    }
}

/// A calibrated space of light (8.6.5.3), of grey (8.6.5.2), of a gamma whose greys are
/// neutral to the byte, and of L*a*b* (8.6.5.4), whose colours no device space's are.
const CALIBRATED: &str = "/Light [/CalRGB << /WhitePoint [.9505 1 1.089] /Gamma [2.2 2.2 2.2] \
    /Matrix [.4124 .2126 .0193 .3576 .7152 .1192 .1805 .0722 .9505] >>] \
    /Grey [/CalGray << /WhitePoint [.9505 1 1.089] /Gamma 1.4 >>] \
    /Lab [/Lab << /WhitePoint [.9505 1 1.089] /Range [-100 100 -100 100] >>]";

/// **A colour of a space that is not a device's is the light it is drawn in, and one with
/// the components of the space asked for stays**, in its space and as it is stated.
#[test]
fn a_calibrated_colour_is_what_it_is_drawn_in() {
    let resources = format!("/ColorSpace << {CALIBRATED} >>");
    let page = "/Light cs .2 .6 .4 sc 0 0 50 50 re f /Grey cs .4 scn 50 0 50 50 re f \
        /Lab CS 60 40 -50 SCN 20 w 0 60 m 90 60 l S";
    let input = document(&resources, page, &[]);
    for (to, stays) in [
        (DeviceSpace::Gray, "/Grey cs .4 scn"),
        (DeviceSpace::Rgb, "/Light cs .2 .6 .4 sc"),
        (DeviceSpace::Cmyk, ""),
    ] {
        let (after, report) = converts("calibrated colours", &input, to);
        let content = content(&after, 4);
        assert!(content.contains(stays), "{to:?}: {content}");
        assert_eq!(
            content.matches("cs").count(),
            usize::from(!stays.is_empty())
        );
        assert!(!content.contains("CS"), "{to:?}: {content}");
        assert_eq!(
            report.colours,
            if stays.is_empty() { 3 } else { 2 },
            "{to:?}"
        );
    }
}

/// **What the space asked for is by default goes** (8.6.5.6), since what is converted is
/// of the space itself: what was painted in the default names it. That of another space
/// stays, and is what a colour of that is drawn in.
#[test]
fn a_default_space_is_named_by_what_was_painted_in_it() {
    let calibrated = CALIBRATED.replace("/Light", "/DefaultRGB");
    let spaces = "/On [/Pattern /DeviceRGB] /Of [/Indexed /DeviceRGB 1 <204060A0C0E0>]";
    let resources = format!(
        "/ColorSpace << {calibrated} {spaces} >> /Pattern << /Shape 6 0 R >> \
         /XObject << /Fm 5 0 R /Own 7 0 R >>"
    );
    let page = ".2 .6 .4 rg 0 0 40 40 re f 0 0 0 1 k 40 0 40 40 re f /DeviceRGB cs .9 .3 .1 sc \
        80 0 40 40 re f /On cs .1 .7 .9 /Shape scn 120 0 40 40 re f /Of cs 1 scn 0 40 40 40 re f \
        .3 .3 .8 RG 10 w 45 60 m 100 60 l S .5 g 150 50 40 40 re f /Fm Do /Own Do";
    let more = [
        // It has the names of the page, and the other its own, with no default.
        form("", ".9 .8 .1 rg 0 100 40 40 re f"),
        cell(2, "/Resources << >>", "0 0 5 10 re f"),
        form("/Resources << >>", ".9 .8 .1 rg 50 100 40 40 re f"),
    ];
    let input = document(&resources, page, &more);
    for to in TARGETS {
        let (after, report) = converts("a default space", &input, to);
        assert_eq!(report.left, []);
        let bytes = after.cos().bytes();
        let is_there = bytes.windows(11).any(|here| here == b"/DefaultRGB");
        assert_eq!(is_there, to != DeviceSpace::Rgb, "{to:?}");
    }
    let (after, _) = converts("a default space", &input, DeviceSpace::Rgb);
    // Three of the page's colours, and one of the form's, are of the default.
    let page = content(&after, 4);
    assert_eq!(
        page.matches("/CS0 cs").count() + page.matches("/CS0 CS").count(),
        3,
        "{page}"
    );
    let form = "/CS0 cs 0.9 0.8 0.1 scn 0 100 40 40 re f";
    assert_eq!(content(&after, 5), form);
    assert_eq!(content(&after, 7), ".9 .8 .1 rg 50 100 40 40 re f");
}

/// **What is painted in a colorant stays on its plate** (8.6.6.4, 8.6.6.5) as it is stated:
/// in one, in more, and by an index among such. The colour that stands in for it is read in
/// what the resources had its space be, also where that goes.
#[test]
fn a_colorant_stays_on_its_plate() {
    let calibrated = CALIBRATED.replace("/Light", "/DefaultRGB");
    let tint = "<< /FunctionType 2 /Domain [0 1] /C0 [1 1 1] /C1 [.2 .6 .4] /N 1 >>";
    let spot = format!("[/Separation /Spot /DeviceRGB {tint}]");
    let page = "/Spot cs 0.5 scn 0 0 50 50 re f /Tones cs 1 sc 50 0 50 50 re f \
        /Both CS 0.3 0.8 SCN 20 w 0 60 m 90 60 l S";
    let both = "/FunctionType 4 /Domain [0 1 0 1] /Range [0 1 0 1 0 1]";
    let more = [raw_stream(both, b"{ dup .5 mul }")];
    for default in ["", calibrated.as_str()] {
        let resources = format!(
            "/ColorSpace << {default} /Spot {spot} /Tones [/Indexed {spot} 1 <40C0>] \
             /Both [/DeviceN [/One /Two] /DeviceRGB 5 0 R] >>"
        );
        let input = document(&resources, page, &more);
        let before = renders(&Document::open(input.clone()).expect("it opens"));
        assert!(ink(&before[0]) > 100, "the page draws something");
        for to in TARGETS {
            let (after, report) = recoloured("colorants", &input, to);
            assert_eq!((report.colours, report.left.len()), (0, 0), "{to:?}");
            assert_eq!(content(&after, 4), words(page.as_bytes()), "{to:?}");
            let is_same = renders(&after)[0].data == before[0].data;
            assert!(is_same, "{to:?}: another picture");
        }
    }
}

/// **A colour is what is in force**: one that a save keeps is there again after its
/// restore, one that a form is drawn in is the form's until it says another, and one
/// that is of no use, for another follows it, goes.
#[test]
fn a_colour_in_force_is_stated_once() {
    let page = "1 0 0 rg 0 1 0 rg 0 0 40 40 re f q 0 0 1 rg 40 0 40 40 re f Q 80 0 40 40 re f \
        .5 g /Fm Do 1 1 0 rg /Fm Do 1 0 1 rg";
    let resources = "/XObject << /Fm 5 0 R >>";
    let more = [form(
        "",
        "0 40 40 40 re f q 0 1 1 rg 40 40 40 40 re f Q 80 40 40 40 re f",
    )];
    let input = document(resources, page, &more);
    let (after, report) = converts("colours in force", &input, DeviceSpace::Gray);
    let wanted = "0.59 g 0 0 40 40 re f q 0.11 g 40 0 40 40 re f Q 80 0 40 40 re f \
        .5 g /Fm Do 0.89 g /Fm Do 0.41 g";
    assert_eq!(content(&after, 4), wanted);
    let wanted = "0 40 40 40 re f q 0.7 g 40 40 40 40 re f Q 80 40 40 40 re f";
    assert_eq!(content(&after, 5), wanted);
    // It is one stream, however often it is drawn.
    assert_eq!(report.written, [at(5), at(4)]);
    assert_eq!(report.colours, 5);
}

/// **What states no colour leaves the one in force as it is**: a pattern by itself in the
/// colour that a form is drawn in, whose space the resources of the form have otherwise,
/// stays by itself; and what does nothing goes, an operator short of its operands and
/// components of no space before a pattern, for in another space they might be enough.
#[test]
fn what_states_no_colour_leaves_it() {
    let calibrated = CALIBRATED.replace("/Light", "/DefaultRGB");
    let named = "/On [/Pattern /DeviceRGB] >> /Pattern << /Shape 7 0 R >>";
    let resources =
        format!("/ColorSpace << {calibrated} {named} /XObject << /Fa 5 0 R /Fb 6 0 R >>");
    let page = "/On cs .1 .2 .9 /Shape scn /Fa Do .8 .1 .2 rg /Fb Do";
    let brings = format!("/Resources << /ColorSpace << {named} >>");
    let more = [
        form(&brings, ".5 sc /Shape scn 0 0 100 100 re f"),
        form(&brings, "1 /Shape scn 100 0 100 100 re f"),
        cell(2, "/Resources << >>", "0 0 5 10 re f"),
    ];
    let input = document(&resources, page, &more);
    for to in TARGETS {
        let (after, report) = converts("patterns by themselves", &input, to);
        assert_eq!(report.left, []);
        assert_eq!(content(&after, 5), "/Shape scn 0 0 100 100 re f", "{to:?}");
        assert_eq!(
            content(&after, 6),
            "/Shape scn 100 0 100 100 re f",
            "{to:?}"
        );
    }

    // After a restore the colour is the one the save kept, and not the last to be stated.
    let page = "8 w 0.05 G q 1 0 0 RG 0 20 m 80 20 l S Q /Cell SCN 0 60 m 80 60 l S";
    let cells = [cell(1, "", "0 1 0 rg 0 0 5 10 re f")];
    let input = document("/Pattern << /Cell 5 0 R >>", page, &cells);
    let (after, _) = converts("a pattern after a restore", &input, DeviceSpace::Gray);
    assert_eq!(content(&after, 4), page.replace("1 0 0 RG", "0.3 G"));
}

/// **The procedures of Type 3 fonts are converted where they are**: a font names what its
/// own come to where they come to something else in the resources of another, one written
/// into what names it as one of its own; what gives a shape alone has the colour of its
/// text, and what says one there goes.
#[test]
fn the_procedures_of_fonts_are_converted_for_each() {
    let spaces = |space: &str| format!("/Resources << /ColorSpace << /Own {space} >> >>");
    let direct = type_3(9, 2, &spaces("/DeviceCMYK"));
    let direct = String::from_utf8(direct).expect("text");
    let resources = format!(
        "/Font << /Fa 5 0 R /Fb 6 0 R /Fc {direct} /Fd 7 0 R /Fe 8 0 R >> \
         /ColorSpace << /Own /DeviceRGB >>"
    );
    let line = |(font, up): (&str, u32)| format!("/{font} 2 Tf 1 0 0 1 4 {up} Tm (abab) Tj ");
    let lines = [("Fa", 4), ("Fb", 44), ("Fc", 84), ("Fd", 124), ("Fe", 164)].map(line);
    let page = format!(".1 .8 .3 rg BT {} ET", lines.concat());
    let more = [
        type_3(9, 2, &spaces("/DeviceRGB")),
        type_3(9, 2, &spaces("/DeviceCMYK")),
        type_3(9, 2, &spaces("/DeviceRGB")),
        // It brings none, and has those of the page.
        type_3(9, 2, ""),
        raw_stream(
            "",
            b"10 0 d0 /Own cs 0 0 5 10 re f .1 .2 .9 rg 5 0 5 5 re f 1 g 6 1 2 2 re f",
        ),
        raw_stream("", b"10 0 0 0 10 10 d1 1 0 0 rg 0 0 5 10 re f"),
    ];
    let input = document(&resources, &page, &more);
    let (after, report) = converts("fonts", &input, DeviceSpace::Rgb);
    assert_eq!(report.left, []);
    // Black in DeviceRGB stays and in DeviceCMYK it is stated, in a copy.
    assert!(content(&after, 9).contains("/Own cs"));
    let (after, report) = converts("fonts", &input, DeviceSpace::Gray);
    assert_eq!(report.left, []);
    // Which is the same in both once it is grey.
    assert_eq!(content(&after, 9).matches(" g ").count(), 3);
    assert!(
        !content(&after, 10).contains("rg"),
        "{}",
        content(&after, 10)
    );
    let streams = |document: &Document| {
        let bytes = document.cos().bytes();
        bytes
            .windows(10)
            .filter(|here| here == b"\nendstream")
            .count()
    };
    assert_eq!(streams(&after), 3);
}

/// What the object `num` of `document` has under `key`, as it is written.
fn stated_under(document: &Document, num: u32, key: &str) -> String {
    let mut out = Vec::new();
    let stated = entry(document, num, key);
    write_object(&mut out, &stated, document.cos().names_table());
    words(&out)
}

/// **What brings no resources has those of what names it**, and what it names of them for
/// its own where it is to name something new: the cell of a pattern that names a space of
/// the page's, and one that paints an uncoloured pattern whose space is another then.
#[test]
fn what_brings_no_resources_is_converted_in_those_around_it() {
    let resources = "/ColorSpace << /Own /DeviceRGB /On [/Pattern /DeviceRGB] >> \
        /Pattern << /Cell 5 0 R /Shape 6 0 R /Mixed 7 0 R >>";
    let page = "/Pattern cs /Cell scn 0 0 180 90 re f /Mixed scn 0 100 180 90 re f";
    let more = [
        cell(1, "", "/Own cs .9 .2 .1 scn 0 0 5 10 re f"),
        cell(2, "", "0 0 5 5 re f"),
        cell(1, "", "/On cs .9 .2 .1 /Shape scn 0 0 5 10 re f"),
    ];
    let input = document(resources, page, &more);
    for to in TARGETS {
        let (after, report) = converts("cells", &input, to);
        assert_eq!(report.left, [], "{to:?}");
        assert_eq!(stated_under(&after, 5, "Resources"), "null");
        let own = stated_under(&after, 7, "Resources");
        let under = match to {
            DeviceSpace::Gray => "[/Pattern /DeviceGray]",
            DeviceSpace::Cmyk => "[/Pattern /DeviceCMYK]",
            DeviceSpace::Rgb => {
                assert_eq!(own, "null");
                continue;
            }
        };
        for (name, is_named) in [
            (under, true),
            ("/Shape 6 0 R", true),
            ("/Cell", false),
            ("/Own", false),
        ] {
            assert_eq!(own.contains(name), is_named, "{name} of {own}");
        }
    }
}

/// **And it is converted for each meaning of its names**: a cell, a font, one written into
/// what names it and one that a graphics state sets, each named by two forms, one of whose
/// spaces is another in each. What names nothing and states no colour is one in both.
#[test]
fn what_brings_no_resources_is_converted_for_each_meaning_of_its_names() {
    let direct = String::from_utf8(type_3(10, 2, "")).expect("text");
    let own = |space: &str| {
        format!(
            "/Resources << /ColorSpace << /Own /{space} >> /Pattern << /Cell 7 0 R >> \
             /Font << /Fa 8 0 R /Fb {direct} /Fd 12 0 R >> \
             /ExtGState << /Fc << /Font [9 0 R 2] >> >> >>"
        )
    };
    let drawn = "/Pattern cs /Cell scn 0 0 200 20 re f BT /Fa 2 Tf 4 30 Td (abab) Tj /Fb 2 Tf \
        100 0 Td (abab) Tj /Fc gs -100 30 Td (abab) Tj /Fd 2 Tf .1 .9 .2 rg 100 0 Td (aa) Tj ET";
    let paints = "/Own cs .5 .25 .75 .125 scn 0 0 5 10 re f .1 .2 .9 rg 5 0 5 5 re f";
    let more = [
        form(&own("DeviceRGB"), drawn),
        form(&own("DeviceCMYK"), drawn),
        cell(1, "", paints),
        type_3(10, 2, ""),
        type_3(10, 1, ""),
        raw_stream("", format!("10 0 d0 {paints}").as_bytes()),
        raw_stream("", b"10 0 0 0 10 10 d1 1 0 0 rg 0 0 5 10 re f"),
        type_3(13, 1, ""),
        raw_stream("", b"10 0 0 0 10 10 d1 0 0 5 10 re f"),
    ];
    let page = "/Fm0 Do 1 0 0 1 0 100 cm /Fm1 Do";
    let input = document("/XObject << /Fm0 5 0 R /Fm1 6 0 R >>", page, &more);
    for to in TARGETS {
        let (after, report) = converts("what two forms name", &input, to);
        assert_eq!(report.left, [], "{to:?}");
        for form in [5, 6] {
            let own = stated_under(&after, form, "Resources");
            assert!(own.contains("/Fd 12 0 R"), "{own}");
        }
    }
}

/// **What it draws is what that is there**: a form that comes to two things in the cells of
/// two patterns, and an image that does in two spaces that one name stands for.
#[test]
fn what_brings_no_resources_draws_what_that_is_there() {
    let resources = "/XObject << /Fm 5 0 R >> /Pattern << /A 6 0 R /B 7 0 R >>";
    let page = "/Pattern cs /A scn 0 0 180 90 re f /B scn 0 100 180 90 re f";
    let more = [
        form("", ".3 g 0 0 5 10 re f 1 0 0 rg 5 0 5 5 re f"),
        cell(1, "", ".3 g /Fm Do"),
        cell(1, "", "1 0 0 rg /Fm Do"),
    ];
    let input = document(resources, page, &more);
    for to in TARGETS {
        let (_, report) = converts("a form in cells", &input, to);
        assert_eq!(report.left, [], "{to:?}");
    }

    let light = CALIBRATED.replace("/Light", "/DefaultRGB");
    let resources = format!(
        "/ColorSpace << {light} >> /XObject << /Im 5 0 R >> /Pattern << /A 6 0 R /B 7 0 R >>"
    );
    let drawn = "q 16 0 0 8 0 0 cm /Im Do Q";
    let more = [
        image(
            "/ColorSpace /DeviceRGB /BitsPerComponent 8",
            &scattered(384),
        ),
        cell(1, "/Resources << /XObject << /Im 5 0 R >> >>", drawn),
        cell(1, "", drawn),
    ];
    let page = "/Pattern cs /A scn 0 0 160 80 re f /B scn 0 100 160 80 re f";
    let input = document(&resources, page, &more);
    for (to, images) in [(DeviceSpace::Gray, 2), (DeviceSpace::Cmyk, 2)] {
        let (_, report) = converts("an image in cells", &input, to);
        assert_eq!((report.images, report.left), (images, Vec::new()), "{to:?}");
    }
}

/// One operator of a stream, with its operands: what states a colour in any of the ways
/// there are, short of operands or in a space that is not there too, and what paints
/// whole pixels in it.
fn operator() -> impl Strategy<Value = String> {
    let one_of = |all: &'static [&'static str]| proptest::sample::select(all);
    let component = || (0..=20u32).prop_map(|part| format!("{}", f64::from(part) / 20.0));
    let components = |least, most| proptest::collection::vec(component(), least..=most);
    let device = one_of(&["g", "rg", "k", "G", "RG", "K"]);
    let sets = one_of(&["sc", "scn", "SC", "SCN"]);
    let spaces = one_of(&[
        "/DeviceGray",
        "/DeviceRGB",
        "/DeviceCMYK",
        "/Pattern",
        "/Light",
        "/Grey",
        "/Lab",
        "/Of",
        "/Own",
        "/Nope",
        "1",
    ]);
    let samples = one_of(&[
        "/G",
        "/RGB",
        "/DeviceCMYK",
        "/Light",
        "/Lab",
        "/Own",
        "[/I /RGB 1 <204060A0C0E0>]",
        "/Nope",
    ]);
    prop_oneof![
        8 => (components(1, 4), device).prop_map(|(components, operator)| {
            format!("{} {operator}", components.join(" "))
        }),
        5 => (spaces, one_of(&["cs", "cs", "CS"])).prop_map(|(name, operator)| {
            format!("{name} {operator}")
        }),
        6 => (components(0, 4), sets).prop_map(|(components, operator)| {
            format!("{} {operator}", components.join(" "))
        }),
        // Of a space for patterns nothing is painted before one is named (8.6.8).
        3 => components(3, 3).prop_map(|of| format!("/On cs {} /Shape scn", of.join(" "))),
        3 => (components(0, 3), one_of(&["/Cell", "/Shape", "/Nope"]), one_of(&["scn", "SCN"]))
            .prop_map(|(components, name, operator)| {
                format!("{} {name} {operator}", components.join(" "))
            }),
        10 => (0..5u32, 0..5u32).prop_map(|(x, y)| format!("{} {} 30 20 re f", 20 * x, 20 * y)),
        4 => (0..5u32, 1..5u32).prop_map(|(x, y)| {
            format!("8 w {} {} m {} {} l S", 20 * x, 20 * y, 20 * x + 40, 20 * y)
        }),
        4 => one_of(&["q", "q", "Q", "Q", "/Plain gs", "/Perceptual ri"])
            .prop_map(String::from),
        3 => one_of(&["/X Do", "/Y Do", "/Z Do"]).prop_map(String::from),
        3 => (0..5u32, 0..5u32, one_of(&["/Red", "/Inks", "/Few"])).prop_map(|(x, y, name)| {
            format!("q 20 0 0 20 {} {} cm {name} Do Q", 20 * x, 20 * y)
        }),
        2 => (0..5u32, 0..5u32, samples).prop_map(|(x, y, space)| {
            let (left, up) = (20 * x, 20 * y);
            format!(
                "q 20 0 0 20 {left} {up} cm BI /W 2 /H 2 /BPC 8 /CS {space} /F /AHx ID \
                 204060 40C0E0 0100FF E03311 104080 01> EI Q"
            )
        }),
        2 => (0..5u32, 0..5u32).prop_map(|(x, y)| {
            format!("BT /T3 1 Tf {} {} Td (ab) Tj ET", 20 * x, 20 * y)
        }),
    ]
}

/// A document whose page is the first of `streams` and draws the rest: two forms, of which
/// the second brings resources with a default of its own, the cells of two patterns, and
/// the glyphs `a` and `b` of a Type 3 font. All but the glyphs name three images too.
fn everything(streams: &[String]) -> Vec<u8> {
    let [page, first, second, cells @ .., one, other] = streams else {
        panic!("a stream for each");
    };
    let [coloured, uncoloured] = cells else {
        panic!("a stream for each");
    };
    let spaces = |default: &str, own: &str| {
        format!(
            "/ColorSpace << {default} {CALIBRATED} /On [/Pattern /DeviceRGB] \
             /Of [/Indexed /DeviceRGB 1 <204060A0C0E0>] /Own {own} >> /ExtGState << /Plain << >> >>"
        )
    };
    let cells = "/Pattern << /Cell 7 0 R /Shape 8 0 R >> /Font << /T3 9 0 R >>";
    let named = |default: &str, own: &str| {
        let images = "/Red 12 0 R /Inks 13 0 R /Few 14 0 R";
        let drawn = format!("/XObject << /X 5 0 R /Y 6 0 R {images} >>");
        format!("{} {drawn} {cells}", spaces(default, own))
    };
    let of_its_own = |default: &str, own: &str| format!("/Resources << {} >>", named(default, own));
    let grey = "/DefaultGray [/CalGray << /WhitePoint [.9505 1 1.089] /Gamma 1.4 >>]";
    let image = |stated: &str, data: &[u8]| {
        let entries = "/Subtype /Image /Width 2 /Height 2";
        raw_stream(&format!("{entries} {stated}"), data)
    };
    let more = [
        form("", first),
        form(&of_its_own(grey, "/DeviceCMYK"), second),
        cell(1, &of_its_own("", "/DeviceRGB"), coloured),
        cell(2, "/Resources << >>", uncoloured),
        type_3(
            10,
            2,
            &format!("/Resources << {} >>", spaces(grey, "/DeviceGray")),
        ),
        raw_stream("", one.as_bytes()),
        raw_stream("", other.as_bytes()),
        image(
            "/ColorSpace /DeviceRGB /BitsPerComponent 4",
            b"\xF0\x4A\x8C\x13\x57\x9E",
        ),
        image(
            "/ColorSpace /DeviceCMYK /BitsPerComponent 2",
            b"\x1B\x72\xC6\x04",
        ),
        image(
            "/ColorSpace [/Indexed /DeviceGray 2 <20D088>] /BitsPerComponent 2",
            b"\x10\x90",
        ),
    ];
    let light = CALIBRATED.replace("/Light", "/DefaultRGB");
    document(&named(&light, "/DeviceRGB"), page, &more)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    /// Whatever states the colours of a page and of what it draws, each is what it was
    /// drawn in converted, and a second conversion finds none to convert.
    #[test]
    fn any_page_is_converted(streams in proptest::collection::vec(
        proptest::collection::vec(operator(), 0..14), 5,
    ), procedures in proptest::collection::vec((
        proptest::sample::select(&["10 0 d0", "10 0 d0", "10 0 0 0 10 10 d1", ""][..]),
        proptest::collection::vec(operator(), 0..5),
    ), 2)) {
        let mut all: Vec<String> = streams.iter().map(|stream| stream.join("\n")).collect();
        let whole = |(first, rest): &(&str, Vec<String>)| {
            // One that names no space has those components in whichever the text's is.
            let selects = |stated: &&String| !stated.starts_with(['0', '1', ' ']) || !stated.to_lowercase().contains(" sc");
            let rest: Vec<&str> = rest.iter().filter(selects).map(String::as_str).collect();
            format!("{first} {}", rest.join("\n"))
        };
        all.extend(procedures.iter().map(whole));
        // Another intent has the colour in force be read again by what it was stated as,
        // which is of the names of the stream that stated it.
        for drawn in &mut all[1..] {
            *drawn = drawn.replace("/Perceptual ri", "");
        }
        let input = everything(&all);
        let before = Document::open(input.clone()).expect("it opens");
        let drawn = renders(&before).remove(0);
        for to in TARGETS {
            let mut editor = before.editor();
            let options = RecolourOptions::to(to);
            let report = recolour::apply(&mut editor, &options).expect("it recolours");
            let after = Document::open(editor.save(&WriteOptions::default())).expect("it opens");
            let other = first_other(&drawn, &renders(&after).remove(0), to);
            let is_held = other.is_none() || !report.left.is_empty();
            prop_assert!(is_held, "{to:?}: {other:?}: {}", content(&after, 4));
            let mut editor = after.editor();
            let again = recolour::apply(&mut editor, &options).expect("it recolours");
            // A form that draws itself is written without that, and what was stated for it
            // is then of no use.
            let found = again.colours + again.images;
            prop_assert!(found == 0, "{to:?}: {}", content(&after, 4));
        }
    }
}

/// **What an annotation and a field state of the appearance that is made of them is
/// converted**: the colours of an annotation, of a widget's border and background, which
/// their number has be of a space, and what the text of a field is set by, wherever each
/// is written. A redaction's is of DeviceRGB in any case (Table 192).
#[test]
fn annotations_state_their_colours_in_the_space() {
    let page = "<< /Type /Page /Parent 2 0 R /Contents 4 0 R /Resources << >> /Annots \
        [<< /Type /Annot /Subtype /Square /Rect [0 0 9 9] /C [1 0 0] /IC [0 .5 1 0] >> 6 0 R \
        << /Type /Annot /Subtype /Redact /Rect [0 0 9 9] /C [] /IC [1 0 0] \
        /DA (/Helv 9 Tf 0 0 1 rg) >>] >>";
    let input = raw_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R /AcroForm 5 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] /MediaBox [0 0 200 200] >>".to_vec(),
        page.as_bytes().to_vec(),
        raw_stream("", b".2 .4 .6 rg 0 0 90 90 re f"),
        b"<< /Fields [7 0 R] /DA (/Helv 0 Tf 0 1 1 0 k) >>".to_vec(),
        b"<< /Type /Annot /Subtype /Widget /Rect [0 0 9 9] /Parent 7 0 R \
            /MK << /BC [.5] /BG [.2 .8 .4] /CA (No colour rg) >> >>"
            .to_vec(),
        b"<< /T (a) /FT /Tx /Kids [6 0 R] /DA (/Helv 9 Tf .5 g 2 Tr) >>".to_vec(),
    ]);
    // By the object and what leads to it there, what it is in each space.
    let stated: [(u32, &[&str], [&str; 3]); 8] = [
        (3, &["Annots", "0", "C"], ["[0.3]", "[1 0 0]", "[0 1 1 0]"]),
        (
            3,
            &["Annots", "0", "IC"],
            ["[0.595]", "[1 0.5 0]", "[0 0.5 1 0]"],
        ),
        (3, &["Annots", "2", "C"], ["[]"; 3]),
        (
            3,
            &["Annots", "2", "IC"],
            ["[0.3 0.3 0.3]", "[1 0 0]", "[1 0 0]"],
        ),
        (6, &["MK", "BC"], ["[0.5]", "[0.5 0.5 0.5]", "[0 0 0 0.5]"]),
        (
            6,
            &["MK", "BG"],
            ["[0.576]", "[0.2 0.8 0.4]", "[0.75 0 0.5 0.2]"],
        ),
        (
            5,
            &["DA"],
            ["0 Tf 0.3 g", "0 Tf 1 0 0 rg", "0 Tf 0 1 1 0 k"],
        ),
        (
            7,
            &["DA"],
            [
                "Tf .5 g 2 Tr",
                "Tf 0.5 0.5 0.5 rg 2 Tr",
                "Tf 0 0 0 0.5 k 2 Tr",
            ],
        ),
    ];
    for (space, to) in TARGETS.into_iter().enumerate() {
        let (after, _) = converts("annotations", &input, to);
        for (object, way, wanted) in stated {
            let found = written(&after, object, way);
            assert!(
                found.ends_with(&format!("{})", wanted[space])) || found == wanted[space],
                "{to:?}: {object} 0 R {way:?} is {found}"
            );
        }
    }
}

/// What stands in the object `num` of `document` by the keys and the places of `way`.
fn written(document: &Document, num: u32, way: &[&str]) -> String {
    let editor = document.editor();
    let mut object = editor.get(at(num)).expect("it is there");
    for step in way {
        let next = match (&object, step.parse::<usize>()) {
            (Object::Array(items), Ok(at)) => items[at].clone(),
            (Object::Dict(dict), _) => dict
                .get(editor.intern(step.as_bytes()))
                .expect(step)
                .clone(),
            (other, _) => panic!("{step} of {other:?}"),
        };
        object = Object::clone(&editor.resolve(&next));
    }
    match &object {
        Object::String(text) => format!("({})", words(&text.bytes)),
        Object::Array(items) => {
            let numbers = items.iter().map(|item| item.as_number().expect("a number"));
            let numbers: Vec<String> = numbers.map(|number| number.to_string()).collect();
            format!("[{}]", numbers.join(" "))
        }
        other => panic!("{other:?}"),
    }
}

/// **What is not read is said not to be**: a page is converted beside a part of its
/// content that does not decode, and so is a form that names one.
#[test]
fn what_is_not_read_is_said_to_stay() {
    let entries = "/Contents [4 0 R 5 0 R] /Resources << /XObject << /Fm 6 0 R /No 5 0 R >> >>";
    let more = [
        b"<< /No /Stream >>".to_vec(),
        form(
            "/Resources << /XObject << /No 5 0 R >> >>",
            "0 0 1 rg 90 0 90 90 re f /No Do",
        ),
    ];
    let page = with_entries(entries, "1 0 0 rg 0 0 90 90 re f /Fm Do", &more);
    // It names its content twice, and the last is what counts.
    let page =
        String::from_utf8(page)
            .expect("text")
            .replacen("/Contents 4 0 R ", "/Content 4 0 R ", 1);
    let (after, report) = converts("unread", page.as_bytes(), DeviceSpace::Gray);
    let unread = ColourLeft {
        within: at(3),
        why: WhyLeft::Unread,
    };
    assert_eq!((report.colours, report.left), (2, vec![unread]));
    assert!(content(&after, 4).starts_with("0.3 g"));
}

/// How many samples each image of [`showing`] has across and down.
const SIDES: (u32, u32) = (16, 8);

/// An image of [`SIDES`], what its dictionary states beside and its data.
fn image(entries: &str, data: &[u8]) -> Vec<u8> {
    let (across, down) = SIDES;
    let keys = "/Type /XObject /Subtype /Image";
    let entries = format!("{keys} /Width {across} /Height {down} {entries}");
    raw_stream(&entries, data)
}

/// The operators that draw the image `name` as the picture `at` of a page of [`showing`], each
/// sample a pixel of its own.
fn picture(name: &str, at: usize) -> String {
    let (left, up) = (4 + at % 9 * 20, 4 + at / 9 * 12);
    let (across, down) = SIDES;
    format!("q {across} 0 0 {down} {left} {up} cm /{name} Do Q ")
}

/// A page that draws the first `drawn` of `objects`, which are images from object 5 on, as
/// `/Im0` and on.
fn showing(resources: &str, drawn: usize, objects: &[Vec<u8>]) -> Vec<u8> {
    let named = |at: usize| format!("/Im{at} {} 0 R ", at + 5);
    let named: String = (0..drawn).map(named).collect();
    let page: String = (0..drawn)
        .map(|at| picture(&format!("Im{at}"), at))
        .collect();
    let resources = format!("/XObject << {named} >> {resources}");
    document(&resources, &page, objects)
}

/// `count` bytes with no pattern to them.
fn scattered(count: usize) -> Vec<u8> {
    let byte = |at: u32| (at.wrapping_mul(2_654_435_761) >> 23) as u8;
    (0..count as u32).map(byte).collect()
}

/// `samples` of [`SIDES`], `components` a pixel of `precision` bits each, as a lossless
/// codestream.
fn codestream(components: u16, precision: u8, samples: &[u8]) -> Vec<u8> {
    let (width, height) = SIDES;
    let bytes = usize::from(precision.div_ceil(8));
    let source = JpxSource {
        width,
        height,
        components,
        precision,
        signed: false,
        colour: JpxColour::Unstated,
        stride: width as usize * usize::from(components) * bytes,
        data: samples,
    };
    jpx_encode(&source, &JpxOptions::default()).expect("a codestream")
}

fn jpeg(colour: JpegSourceColour, samples: &[u8]) -> Vec<u8> {
    let (width, height) = SIDES;
    let source = JpegSource {
        width,
        height,
        colour,
        stride: width as usize * usize::from(colour.components()),
        data: samples,
    };
    jpeg_encode(&source, &JpegOptions::default()).expect("a JPEG")
}

/// The values of each pixel of `image`, as they are stored (8.9.3).
fn values(image: &ImageSamples) -> Vec<Vec<u32>> {
    let bits = usize::from(image.bits_per_component);
    let across = image.width as usize * usize::from(image.components);
    let row = (across * bits).div_ceil(8);
    let value = |down: usize, at: usize| {
        let bits = (0..bits).map(|bit| down * row * 8 + at * bits + bit);
        bits.fold(0, |value, bit| {
            let byte = image.samples[bit / 8];
            value << 1 | u32::from(byte >> (7 - bit % 8) & 1)
        })
    };
    let rows = 0..image.height as usize;
    rows.flat_map(|down| {
        let values: Vec<u32> = (0..across).map(|at| value(down, at)).collect();
        let pixels = values.chunks_exact(usize::from(image.components));
        pixels.map(<[u32]>::to_vec).collect::<Vec<_>>()
    })
    .collect()
}

/// The light that `components` of `space` are (8.6.4), each channel of one.
fn light_of(space: &ImageSpace, components: &[f64]) -> [f64; 3] {
    match (space, components) {
        (ImageSpace::DeviceGray, [grey]) => [*grey; 3],
        (ImageSpace::DeviceRgb, [red, green, blue]) => [*red, *green, *blue],
        (ImageSpace::DeviceCmyk, [cyan, magenta, yellow, black]) => {
            [cyan, magenta, yellow].map(|ink| (1.0 - ink) * (1.0 - black))
        }
        (ImageSpace::Indexed { base, high, lookup }, [index]) => {
            let each = match **base {
                ImageSpace::DeviceGray => 1,
                ImageSpace::DeviceRgb => 3,
                _ => 4,
            };
            let index = index.clamp(0.0, f64::from(*high)) as usize;
            let entry = &lookup[index * each..][..each];
            let entry: Vec<f64> = entry.iter().map(|byte| f64::from(*byte) / 255.0).collect();
            light_of(base, &entry)
        }
        other => panic!("{other:?}"),
    }
}

/// What each pixel of `image` is drawn in, in whole levels of `most` a channel.
fn lit(image: &ImageSamples, most: f64) -> Vec<[f64; 3]> {
    let space = image.color_space.clone().unwrap_or(match image.components {
        1 => ImageSpace::DeviceGray,
        3 => ImageSpace::DeviceRgb,
        _ => ImageSpace::DeviceCmyk,
    });
    let last = f64::from((1u32 << image.precision) - 1);
    let whole = match space {
        ImageSpace::Indexed { .. } => (0.0, last),
        _ => (0.0, 1.0),
    };
    let pixel = |values: Vec<u32>| {
        let component = |(at, value): (usize, u32)| {
            let (low, high) = image.decode.get(at).copied().unwrap_or(whole);
            low + f64::from(value) * (high - low) / last
        };
        let components: Vec<f64> = values.into_iter().enumerate().map(component).collect();
        light_of(&space, &components).map(|channel| (channel * most).round())
    };
    values(image).into_iter().map(pixel).collect()
}

/// What light of `most` a channel is in the space `to`, in whole levels of as many.
fn stated_as(to: DeviceSpace, [red, green, blue]: [f64; 3], most: f64) -> Vec<u32> {
    let lightest = red.max(green).max(blue);
    let ink = |light: f64| match lightest > 0.0 {
        true => (most * (lightest - light) / lightest).round(),
        false => 0.0,
    };
    let stated = match to {
        DeviceSpace::Gray => vec![((30.0 * red + 59.0 * green + 11.0 * blue) / 100.0).round()],
        DeviceSpace::Rgb => vec![red, green, blue],
        DeviceSpace::Cmyk => vec![ink(red), ink(green), ink(blue), most - lightest],
    };
    stated.into_iter().map(|level| level as u32).collect()
}

/// The device space whose components those of `space` are.
fn family(space: Option<&ImageSpace>, components: u8) -> DeviceSpace {
    match (space, components) {
        (Some(ImageSpace::Indexed { base, .. }), _) => family(Some(base), 0),
        (Some(ImageSpace::DeviceGray), _) | (None, 1) => DeviceSpace::Gray,
        (Some(ImageSpace::DeviceRgb), _) | (None, 3) => DeviceSpace::Rgb,
        (Some(ImageSpace::DeviceCmyk), _) | (None, 4) => DeviceSpace::Cmyk,
        other => panic!("{other:?}"),
    }
}

/// Holds the image `num` of `after` to having for each sample of that of `before` what that is
/// drawn in converted to `to`, or to being the same image where it was of that space.
#[track_caller]
fn is_converted(before: &Document, after: &Document, num: u32, to: DeviceSpace) {
    let samples = |document: &Document| document.image_samples(at(num));
    let [was, is] = [before, after].map(|document| samples(document).expect("its samples"));
    if family(was.color_space.as_ref(), was.components) == to {
        assert!(was == is, "{num} 0 R to {to:?}: another image");
        return;
    }
    let most: f64 = if was.precision > 8 { 65_535.0 } else { 255.0 };
    let light = lit(&was, most).into_iter();
    let wanted = light.map(|light| stated_as(to, light, most));
    let found = values(&is).into_iter().map(|values| match &is.color_space {
        Some(ImageSpace::Indexed { high, lookup, .. }) => {
            let each = lookup.len() / (usize::from(*high) + 1);
            let index = values[0].min(u32::from(*high)) as usize;
            let entry = &lookup[index * each..][..each];
            entry.iter().map(|byte| u32::from(*byte)).collect()
        }
        _ => values,
    });
    assert_eq!(family(is.color_space.as_ref(), is.components), to);
    assert_eq!((is.width, is.height), (was.width, was.height));
    assert_eq!(is.decode, [], "{num} 0 R to {to:?}");
    for (pixel, (wanted, found)) in wanted.zip(found).enumerate() {
        assert_eq!(found, wanted, "{num} 0 R to {to:?}: sample {pixel}");
    }
}

/// How far the pages of two documents are apart, by the most that a byte of the first once it
/// is converted to `to` is from that of the second.
fn apart(before: &Document, after: &Document, to: DeviceSpace) -> u8 {
    let pictures = renders(before).into_iter().zip(renders(after));
    let far = pictures.flat_map(|(before, after)| {
        let wanted = converted(&before, to);
        let bytes = wanted.into_iter().zip(after.data.clone());
        bytes.map(|(wanted, found)| wanted.abs_diff(found))
    });
    far.max().unwrap_or(0)
}

/// ED-06a.2's exit test: the samples of an image in a device space, and the colours that one
/// chooses among, are those of the original converted: of one bit a sample to eight, under a
/// `/Decode` and without, by each codec there is; and the page draws them so.
#[test]
fn images_convert_by_the_device_formulas() {
    let few = "<204060 A0C0E0 FF8001 0A0B0C 7F7F80 C01133>";
    let many: String = scattered(1_024)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let many = format!("[/Indexed /DeviceCMYK 255 <{many}>]");
    let fax = ccitt_g4_encode(&CcittSource {
        columns: 16,
        rows: 8,
        black_is_1: false,
        stride: 2,
        end_of_block: true,
        data: &scattered(16),
    });
    let of = |space: &str, bits: u32| format!("/ColorSpace {space} /BitsPerComponent {bits}");
    let coded = |space: &str, filter: &str| format!("{} /Filter /{filter}", of(space, 8));
    let images = [
        image(&of("/DeviceGray", 1), &scattered(16)),
        image(
            &format!("{} /Decode [1 0]", of("/DeviceGray", 2)),
            &scattered(32),
        ),
        image(&of("/DeviceGray", 4), &scattered(64)),
        image(
            &format!("{} /Decode [.2 .7]", of("/DeviceGray", 8)),
            &scattered(128),
        ),
        image(&of("/DeviceRGB", 1), &scattered(48)),
        image(&of("/DeviceRGB", 4), &scattered(192)),
        image(&of("/DeviceRGB", 8), &scattered(384)),
        image(
            &format!("{} /Decode [0 .5 1 0 .2 .8]", of("/DeviceRGB", 8)),
            &scattered(384),
        ),
        image(&of("/DeviceCMYK", 2), &scattered(128)),
        image(&of("/DeviceCMYK", 8), &scattered(512)),
        image(
            &format!("{} /Decode [1 0 1 0 1 0 1 0]", of("/DeviceCMYK", 8)),
            &scattered(512),
        ),
        image(
            &of(&format!("[/Indexed /DeviceRGB 5 {few}]"), 4),
            &scattered(64),
        ),
        image(
            &of(&format!("[/Indexed /DeviceRGB 1 {few}]"), 1),
            &scattered(16),
        ),
        image(
            &format!(
                "{} /Decode [3 0]",
                of("[/Indexed /DeviceGray 3 <10C04080>]", 2)
            ),
            &scattered(32),
        ),
        image(&of(&many, 8), &scattered(128)),
        image(
            &format!(
                "{} /Filter /CCITTFaxDecode /DecodeParms << /K -1 /Columns 16 /Rows 8 >>",
                of("/DeviceGray", 1)
            ),
            &fax.expect("a fax"),
        ),
        image(
            &coded("/DeviceRGB", "FlateDecode"),
            &zlib_compress(&scattered(384)),
        ),
        image(
            &coded("/DeviceGray", "DCTDecode"),
            &jpeg(JpegSourceColour::Gray, &scattered(128)),
        ),
        image(
            &coded("/DeviceRGB", "DCTDecode"),
            &jpeg(JpegSourceColour::Rgb, &scattered(384)),
        ),
        image(
            &coded("/DeviceGray", "JPXDecode"),
            &codestream(1, 8, &scattered(128)),
        ),
        // Of what its codec says by itself.
        image("/Filter /JPXDecode", &codestream(3, 8, &scattered(384))),
        image(
            &coded("/DeviceCMYK", "JPXDecode"),
            &codestream(4, 8, &scattered(512)),
        ),
    ];
    let input = showing("", images.len(), &images);
    let before = Document::open(input.clone()).expect("it opens");
    for to in TARGETS {
        let (after, report) = converts("images", &input, to);
        assert_eq!((report.left.len(), report.colours), (0, 0), "{to:?}");
        let mut stay = 0;
        for num in (5..).take(images.len()) {
            is_converted(&before, &after, num, to);
            let was = before.image_samples(at(num)).expect("its samples");
            stay += usize::from(family(was.color_space.as_ref(), was.components) == to);
        }
        assert_eq!(report.images, images.len() - stay, "{to:?}");
        assert_eq!(report.written.len(), report.images, "{to:?}");
    }
}

/// **An image of more than eight bits a sample is converted at sixteen**, one that a codec
/// codes in twelve and one that is written into the content too, and is drawn at eight
/// within a level of what it was.
#[test]
fn deep_images_are_converted_at_sixteen_bits() {
    let of = |space: &str| format!("/ColorSpace {space} /BitsPerComponent 16");
    let images = [
        image(&of("/DeviceGray"), &scattered(256)),
        image(
            &format!("{} /Decode [1 0]", of("/DeviceGray")),
            &scattered(256),
        ),
        image(&of("/DeviceRGB"), &scattered(768)),
        image(&of("/DeviceCMYK"), &scattered(1_024)),
        image(
            &format!("{} /Filter /JPXDecode", of("/DeviceRGB")),
            &codestream(3, 16, &scattered(768)),
        ),
        image(
            "/ColorSpace /DeviceGray /Filter /DCTDecode",
            &twelve_bit_jpeg(),
        ),
    ];
    let digits: String = scattered(768)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let inline = format!("BI /W 16 /H 8 /CS /RGB /BPC 16 /F /AHx ID {digits}> EI");
    let mut page: String = (0..images.len())
        .map(|at| picture(&format!("Im{at}"), at))
        .collect();
    page.push_str(&picture("Im", 9).replace("/Im Do", &inline));
    let named = (0..images.len()).map(|at| format!("/Im{at} {} 0 R ", at + 5));
    let named = format!("/XObject << {} >>", named.collect::<String>());
    let input = document(&named, &page, &images);
    let before = Document::open(input.clone()).expect("it opens");
    for to in TARGETS {
        let (after, report) = recoloured("deep images", &input, to);
        assert_eq!(report.left, [], "{to:?}");
        for num in (5..).take(images.len()) {
            is_converted(&before, &after, num, to);
        }
        assert!(apart(&before, &after, to) <= 1, "{to:?}");
        let (_, again) = recoloured("deep images again", after.cos().bytes(), to);
        assert_eq!(again.images, 0, "{to:?}");
    }
}

/// What the object `num` of `document` has under `key`, resolved, and its dictionary.
fn entry(document: &Document, num: u32, key: &str) -> Object {
    let editor = document.editor();
    let object = editor.get(at(num)).expect("it is there");
    let dict = object.as_dict().expect("a dictionary");
    let value = dict.get(editor.intern(key.as_bytes()));
    value.cloned().unwrap_or(Object::Null)
}

/// A JPEG 2000 file of a codestream of red, green, blue and how opaque each pixel is, which
/// the others are multiplied by where `is_multiplied` (T.800 I.5.3.6).
fn translucent(is_multiplied: bool, codestream: &[u8]) -> Vec<u8> {
    let boxed = |kind: &[u8; 4], body: &[u8]| {
        let length = u32::try_from(body.len() + 8).expect("a small box");
        [&length.to_be_bytes()[..], kind, body].concat()
    };
    let (width, height) = SIDES;
    let sides = [height.to_be_bytes(), width.to_be_bytes()].concat();
    let kind = 1 + u16::from(is_multiplied);
    let channels = [4, 0, 0, 1, 1, 0, 2, 2, 0, 3, 3, kind, 0].map(u16::to_be_bytes);
    let header = [
        boxed(b"ihdr", &[&sides[..], &[0, 4, 7, 7, 0, 0]].concat()),
        boxed(b"colr", &[1, 0, 0, 0, 0, 0, 16]),
        boxed(b"cdef", &channels.concat()),
    ];
    [
        boxed(b"jP  ", &[0x0D, 0x0A, 0x87, 0x0A]),
        boxed(b"ftyp", b"jp2 \0\0\0\0jp2 "),
        boxed(b"jp2h", &header.concat()),
        boxed(b"jp2c", codestream),
    ]
    .concat()
}

/// **What masks an image masks what it comes to**: a colour key stays over samples that do and
/// is a stencil over those that are written anew (8.9.6.4), a mask of its own stays, and one
/// that the image was blended by has it no more (11.6.5.3); and a codestream that is as
/// opaque as it says is so by a soft mask (Table 89).
#[test]
fn what_masks_an_image_masks_what_it_comes_to() {
    let of =
        |space: &str, entries: &str| format!("/ColorSpace {space} /BitsPerComponent 8 {entries}");
    let opaque: Vec<u8> = scattered(128);
    let soft = |entries: &str| image(&of("/DeviceGray", entries), &opaque);
    let stencil = image("/ImageMask true /BitsPerComponent 1", &scattered(16));
    let light = scattered(384);
    // Blended with the matte .2 .6 1 by what is seen of each.
    let blended: Vec<u8> = light
        .iter()
        .enumerate()
        .map(|(at, own)| {
            let matte = [51u32, 153, 255][at % 3];
            let part = u32::from(opaque[at / 3]);
            ((u32::from(*own) * part + matte * (255 - part) + 127) / 255) as u8
        })
        .collect();
    let four: Vec<u8> = (0..128usize)
        .flat_map(|at| {
            [
                light[at * 3],
                light[at * 3 + 1],
                light[at * 3 + 2],
                opaque[at],
            ]
        })
        .collect();
    let multiplied: Vec<u8> = four
        .chunks_exact(4)
        .flat_map(|pixel| {
            let by = |value: u8| (u32::from(value) * u32::from(pixel[3]) / 255) as u8;
            [by(pixel[0]), by(pixel[1]), by(pixel[2]), pixel[3]]
        })
        .collect();
    let coded = |code: u32| format!("/Filter /JPXDecode /SMaskInData {code}");
    let own = [false, true].map(|is_multiplied| {
        let samples = if is_multiplied { &multiplied } else { &four };
        translucent(is_multiplied, &codestream(4, 8, samples))
    });
    let indexed = "[/Indexed /DeviceRGB 3 <204060 A0C0E0 FF8001 0A0B0C>]";
    let keyed = "/Mask [0 99 20 255 0 255]";
    // By the image and what masks it, what each entry is once it is another.
    let photo = jpeg(JpegSourceColour::Rgb, &light);
    let cases: [(&str, Vec<Vec<u8>>, &str, &str); 12] = [
        (
            "a colour key",
            vec![image(&of("/DeviceRGB", keyed), &light)],
            "a stencil",
            "none",
        ),
        (
            "a colour key over a JPEG",
            vec![image(
                &of("/DeviceRGB", &format!("/Filter /DCTDecode {keyed}")),
                &photo,
            )],
            "a stencil",
            "none",
        ),
        (
            "a colour key over a codestream of four bits",
            vec![image(
                "/Filter /JPXDecode /ColorSpace /DeviceRGB /Mask [0 5 1 15 0 15]",
                &codestream(
                    3,
                    4,
                    &light.iter().map(|value| value >> 4).collect::<Vec<_>>(),
                ),
            )],
            "a stencil",
            "none",
        ),
        (
            "a colour key of what chooses",
            vec![image(&of(indexed, "/Mask [1 2]"), &[0, 1, 2, 3].repeat(32))],
            "a key",
            "none",
        ),
        (
            "a stencil",
            vec![
                image(&of("/DeviceRGB", "/Mask 6 0 R"), &light),
                stencil.clone(),
            ],
            "a stencil",
            "none",
        ),
        (
            "a soft mask over a key",
            vec![
                image(&of("/DeviceRGB", &format!("/SMask 6 0 R {keyed}")), &light),
                soft(""),
            ],
            "none",
            "a mask",
        ),
        (
            "a matte",
            vec![
                image(&of("/DeviceRGB", "/SMask 6 0 R"), &blended),
                soft("/Matte [.2 .6 1]"),
            ],
            "none",
            "a mask",
        ),
        (
            "a matte of no colour of it",
            vec![
                image(&of("/DeviceRGB", "/SMask 6 0 R"), &light),
                soft("/Matte [.2]"),
            ],
            "none",
            "a mask",
        ),
        (
            "its own opacity",
            vec![image(&coded(1), &own[0])],
            "none",
            "a mask",
        ),
        (
            "its own opacity over a key",
            vec![image(&format!("{} {keyed}", coded(1)), &own[0])],
            "none",
            "a mask",
        ),
        (
            "its own opacity, multiplied",
            vec![image(&coded(2), &own[1])],
            "none",
            "a mask",
        ),
        (
            "its own opacity, unused",
            vec![image(&coded(0), &own[0])],
            "none",
            "none",
        ),
    ];
    for (what, objects, explicit, is_soft) in &cases {
        let input = showing("", 1, objects);
        let before = Document::open(input.clone()).expect("it opens");
        assert!(ink(&renders(&before)[0]) > 40, "{what} draws something");
        // Its own space is light, so that inks are drawn in the bytes it was.
        for to in [DeviceSpace::Gray, DeviceSpace::Cmyk] {
            let (after, report) = recoloured(what, &input, to);
            assert_eq!(
                (report.images, report.left),
                (1, vec![]),
                "{what} to {to:?}"
            );
            let far = apart(&before, &after, to);
            let most = u8::from(to == DeviceSpace::Gray);
            assert!(far <= most, "{what} to {to:?}: {far} levels");
            let kind = |key: &str| match entry(&after, 5, key) {
                Object::Null => "none",
                Object::Array(_) => "a key",
                Object::Ref(mask) if entry(&after, mask.num, "ImageMask") != Object::Null => {
                    "a stencil"
                }
                Object::Ref(mask) => {
                    let matte = entry(&after, mask.num, "Matte");
                    assert_eq!(matte, Object::Null, "{what} to {to:?}");
                    "a mask"
                }
                other => panic!("{other:?}"),
            };
            assert_eq!(
                [kind("Mask"), kind("SMask")],
                [*explicit, *is_soft],
                "{what} to {to:?}"
            );
            let saved = after.cos().bytes().to_vec();
            let (_, again) = recoloured(what, &saved, to);
            assert_eq!(again, RecolourReport::default(), "{what} to {to:?}");
        }
    }
}

/// How many images `document` holds.
fn images_of(document: &Document) -> usize {
    let editor = document.editor();
    let subtype = editor.intern(b"Subtype");
    let is_image = |num: &u32| {
        let object = editor.get(at(*num));
        let subtype = object.and_then(|object| object.as_dict()?.get_name(subtype));
        subtype == Some(editor.intern(b"Image"))
    };
    let every = 1..=document.cos().max_object_number();
    every.filter(is_image).count()
}

/// **An image is converted for each way it is drawn**, once where it comes to the same: in a
/// default space of the page and in none of a form, and so also where in one of them it
/// stays; and one that is the mask of another stays that beside.
#[test]
fn an_image_is_converted_for_each_way_it_is_drawn() {
    let of = |space: &str, entries: &str| {
        let entries = format!("/ColorSpace {space} /BitsPerComponent 8 {entries}");
        image(&entries, &scattered(512))
    };
    let own = "/Resources << /XObject << /Im0 5 0 R >> >>";
    let twice = format!("{} {}", picture("Im0", 20), picture("Im0", 21));
    let objects = [
        of("/DeviceRGB", ""),
        of("/DeviceCMYK", "/SMask 7 0 R"),
        of("/DeviceGray", ""),
        form(own, &twice),
        form("", &picture("Im0", 30)),
    ];
    let names = "/Im0 5 0 R /Im1 6 0 R /Im2 7 0 R /Fa 8 0 R /Fb 9 0 R";
    let light = CALIBRATED.replace("/Light", "/DefaultRGB");
    let resources = format!("/XObject << {names} >> /ColorSpace << {light} >>");
    let page: String = (0..3).map(|at| picture(&format!("Im{at}"), at)).collect();
    let page = format!("{page} {} /Fa Do /Fb Do", picture("Im0", 10));
    let input = document(&resources, &page, &objects);
    let before = Document::open(input.clone()).expect("it opens");
    for (to, converted, there) in [
        // What the page and the form that brings no resources have the first in, what the
        // other form has it in, and the second. The mask is of the space.
        (DeviceSpace::Gray, 3, 4),
        // The mask, and what the page draws of it.
        (DeviceSpace::Cmyk, 3, 5),
        // The first stays in the form, and is what it was by the default in the page.
        (DeviceSpace::Rgb, 3, 5),
    ] {
        let (after, report) = recoloured("images", &input, to);
        assert_eq!((report.images, report.left), (converted, vec![]), "{to:?}");
        assert_eq!(images_of(&after), there, "{to:?}");
        // Of the second what is seen is mixed with the page after the conversion.
        assert!(apart(&before, &after, to) <= 1, "{to:?}");
        let mask = after.image_samples(at(7)).expect("the mask");
        assert_eq!(mask.color_space, Some(ImageSpace::DeviceGray), "{to:?}");
        let (_, again) = recoloured("images again", after.cos().bytes(), to);
        assert_eq!(again, RecolourReport::default(), "{to:?}");
    }
}

/// **An image that is drawn nowhere is converted too**, and a page's thumbnail where the space
/// is one that it may be in (12.3.4); a stencil has no colours.
#[test]
fn what_is_drawn_nowhere_is_converted() {
    let light = "/ColorSpace /DeviceRGB /BitsPerComponent 8";
    let thumbnail = format!("/Width 16 /Height 8 {light}");
    let images = [
        image(
            "/ColorSpace /DeviceGray /BitsPerComponent 8",
            &scattered(128),
        ),
        image(light, &scattered(384)),
        // It need not say what it is.
        raw_stream(&thumbnail, &scattered(384)),
        image("/ImageMask true /BitsPerComponent 1", &scattered(16)),
    ];
    let named = "/XObject << /Im0 5 0 R /Im1 6 0 R /Im3 8 0 R >>";
    let entries = format!("/Resources << {named} >> /Thumb 7 0 R");
    let input = with_entries(&entries, &picture("Im0", 0), &images);
    let before = Document::open(input.clone()).expect("it opens");
    for (to, wanted) in [
        (DeviceSpace::Gray, 2),
        // The first and the second.
        (DeviceSpace::Cmyk, 2),
        // The first.
        (DeviceSpace::Rgb, 1),
    ] {
        let (after, report) = recoloured("a thumbnail", &input, to);
        assert_eq!((report.images, report.left), (wanted, vec![]), "{to:?}");
        is_converted(&before, &after, 5, to);
        is_converted(&before, &after, 6, to);
        // The thumbnail has the samples of the second.
        let samples = |document: &Document, num| document.cos().stream_decoded(at(num));
        let wanted = match to {
            DeviceSpace::Cmyk => samples(&before, 7),
            _ => samples(&after, 6),
        };
        assert_eq!(samples(&after, 7).ok(), wanted.ok(), "{to:?}");
        let space = |num| entry(&after, num, "ColorSpace");
        assert_eq!(space(7) == space(6), to != DeviceSpace::Cmyk, "{to:?}");
        assert_eq!(entry(&after, 8, "ColorSpace"), Object::Null, "{to:?}");
    }
}

/// Each inline image that the page of `document` draws: what its dictionary states, and its
/// data.
fn inline_images(document: &Document) -> Vec<(String, Vec<u8>)> {
    let content = document.cos().stream_decoded(at(4)).expect("it decodes");
    let mut operations = Operations::new(&content);
    let mut images = Vec::new();
    while let Some(operation) = operations.next_operation() {
        if let Some((entries, data)) = operation.inline_image_parts() {
            images.push((words(entries), data.to_vec()));
        }
    }
    images
}

/// **An image that is written into the content is converted where it is** (8.9.7), what chooses
/// colours by those and any other by its samples, by the short names and the long; it ends
/// where it did whatever its data holds, and one whose colours stay is what it was, by a
/// name of the resources where the default that it was read through goes.
#[test]
fn inline_images_are_converted_where_they_are() {
    let inline = |at: usize, entries: &str, data: &[u8]| {
        let (left, up) = (4 + at % 9 * 20, 4 + at / 9 * 12);
        let begins = format!("q 16 0 0 8 {left} {up} cm BI /W 16 /H 8 {entries}\nID ");
        [begins.as_bytes(), data, b"\nEI Q "].concat()
    };
    // Greys that no codec makes less of, among them what ends such an image.
    let mut greys = scattered(128);
    greys[40..45].copy_from_slice(b"\nEI /");
    let greys: Vec<u8> = greys.into_iter().flat_map(|grey| [grey; 3]).collect();
    let packed = zlib_compress(&scattered(512));
    let few = "[/I /RGB 3 <204060 A0C0E0 FF8001 0A0B0C>]";
    let images = [
        inline(0, "/BPC 8 /CS /RGB", &greys),
        inline(1, "/BPC 4 /CS /G /D [1 0]", &scattered(64)),
        inline(
            2,
            &format!("/CS /CMYK /BPC 8 /F /Fl /L {}", packed.len()),
            &packed,
        ),
        inline(3, &format!("/CS {few} /BPC 2"), &scattered(32)),
        inline(4, "/ColorSpace /Light /BitsPerComponent 8", &greys),
        b".2 .9 .4 rg ".to_vec(),
        inline(5, "/IM true /D [1 0]", &scattered(16)),
    ];
    let resources = format!("/Resources << /ColorSpace << {CALIBRATED} >> >>");
    let input = with_bytes(&resources, &images.concat(), &[]);
    let before = Document::open(input.clone()).expect("it opens");
    let was = inline_images(&before);
    assert_eq!(was.len(), 6);
    for (to, converted) in [
        (DeviceSpace::Gray, 4),
        (DeviceSpace::Rgb, 2),
        (DeviceSpace::Cmyk, 4),
    ] {
        let (after, report) = converts("inline images", &input, to);
        assert_eq!((report.images, report.left), (converted, vec![]), "{to:?}");
        assert_eq!(report.written, [at(4)], "{to:?}");
        let is = inline_images(&after);
        assert_eq!(is.len(), 6, "{to:?}");
        let changed = was.iter().zip(&is).filter(|(was, is)| was != is).count();
        assert_eq!(changed, converted, "{to:?}");
        assert_eq!(is[5], was[5], "{to:?}: the stencil");
        // One of what was to end it, and is written in digits.
        let in_digits = is
            .iter()
            .filter(|(entries, _)| entries.contains("/ASCIIHex"));
        let is_grey = to == DeviceSpace::Gray;
        assert_eq!(in_digits.count(), usize::from(is_grey), "{to:?}");
        for (entries, data) in &is {
            let mut keys = entries.split_ascii_whitespace();
            if keys.any(|key| key == "/L" || key == "/Length") {
                assert_eq!(keys.next(), Some(data.len().to_string().as_str()), "{to:?}");
            }
        }
    }

    let light = CALIBRATED.replace("/Light", "/DefaultRGB");
    let resources = format!("/Resources << /ColorSpace << {light} >> >>");
    let images = [
        inline(0, "/BPC 8 /CS /RGB", &greys),
        inline(1, &format!("/CS {few} /BPC 2"), &scattered(32)),
    ];
    let input = with_bytes(&resources, &images.concat(), &[]);
    for to in TARGETS {
        let (after, report) = converts("inline images of a default", &input, to);
        assert_eq!((report.images, report.left), (2, vec![]), "{to:?}");
        let is = inline_images(&after);
        let is_named = is[0].0.contains("/ColorSpace /CS0");
        assert_eq!(is_named, to == DeviceSpace::Rgb, "{to:?}");
        // One can name no space that another chooses colours in.
        assert!(is[1].0.contains("/Indexed /Device"), "{to:?}: {}", is[1].0);
    }
}

/// **What is not converted is said to stay, and is what it was**: what does not read as an
/// image, what would be read as more than one may, and what is masked in a way that no
/// other image can be.
#[test]
fn an_image_that_stays_is_said_to() {
    let of = |entries: &str| format!("/ColorSpace /DeviceRGB /BitsPerComponent 8 {entries}");
    let coded = "/Filter /DCTDecode";
    let huge = format!("/Subtype /Image /Width 60000 /Height 60000 {}", of(""));
    let own = translucent(false, &codestream(4, 8, &scattered(512)));
    let images = [
        // What the page draws first, and is converted.
        image(&of(""), &scattered(384)),
        image("/Filter /JPXDecode /SMaskInData 1 /SMask 10 0 R", &own),
        image(&of(coded), b"no JPEG"),
        image(
            "/ColorSpace /DeviceRGB /BitsPerComponent 5",
            &scattered(384),
        ),
        raw_stream(&huge, &scattered(384)),
        image(
            "/ColorSpace /DeviceGray /BitsPerComponent 8",
            &scattered(128),
        ),
    ];
    let input = showing("", 5, &images);
    let before = Document::open(input.clone()).expect("it opens");
    for to in [DeviceSpace::Gray, DeviceSpace::Cmyk] {
        let (after, report) = recoloured("images that stay", &input, to);
        let left = [
            (6, WhyLeft::Masked),
            (7, WhyLeft::Unread),
            (8, WhyLeft::Unread),
            (9, WhyLeft::TooLarge),
        ];
        let left = left.map(|(num, why)| ColourLeft {
            within: at(num),
            why,
        });
        assert_eq!((report.images, report.left), (1, left.to_vec()), "{to:?}");
        for num in 6..=10 {
            let of = |document: &Document| {
                let object = document.editor().get(at(num)).expect("it is there");
                let dict = object.as_dict().expect("a dictionary").clone();
                let mut spelled = Vec::new();
                let names = document.cos().names_table();
                write_object(&mut spelled, &Object::Dict(dict), names);
                (words(&spelled), document.cos().stream_raw(at(num)).ok())
            };
            assert!(of(&before) == of(&after), "{to:?}: {num} 0 R");
        }
    }
}
