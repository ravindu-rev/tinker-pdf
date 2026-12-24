//! ED-06a: a document recoloured to one device space.
//!
//! The fixtures paint whole pixels in one opaque paint each, so that a page and its
//! recolouring are the same picture to the byte once each pixel of the first is
//! converted by the relations of the device spaces, which are written out here again
//! over the bytes a page is drawn in ([`converted`]).

use std::sync::Arc;

use proptest::prelude::*;
use tinker_pdf::recolour::{
    self, ColourLeft, DeviceSpace, RecolourOptions, RecolourReport, WhyLeft,
};
use tinker_pdf::{
    Bitmap, Document, DocumentEditor, ImageSamples, ImageSpace, ObjRef, PlateKind, RenderOptions,
    SeparationOptions, WriteOptions,
};
use tinker_pdf_color::function::parse_postscript;
use tinker_pdf_color::icc::{Conversion, Transforms};
use tinker_pdf_color::{ColorSpace, Function};
use tinker_pdf_content::filter::Operations;
use tinker_pdf_content::Token;
use tinker_pdf_cos::write::write_object;
use tinker_pdf_cos::{Dict, Object, Resolve};
use tinker_pdf_filters::{
    ccitt_g4_encode, jpeg_encode, jpx_encode, zlib_compress, CcittSource, JpegOptions, JpegSource,
    JpegSourceColour, JpxColour, JpxOptions, JpxSource,
};
use tinker_pdf_render::mesh::{read_mesh, Mesh};
use tinker_pdf_render::MeshParams;

mod codec_support;
mod icc_support;
mod render_support;
mod written_support;
use codec_support::{jp2, Last};
use icc_support::{cmyk_profile, rgb_profile};
use render_support::{ink, intent_lut_profile, raw_pdf, raw_stream, twelve_bit_jpeg};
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

fn pictures(document: &Document) -> Vec<Vec<u8>> {
    let renders = renders(document).into_iter();
    renders.map(|picture| picture.data).collect()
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

/// The first pixel of `after` that is not that of `before` converted to `to`, by more than
/// `most` levels.
fn first_other(before: &Bitmap, after: &Bitmap, to: DeviceSpace, most: u8) -> Option<String> {
    let wanted = converted(before, to);
    let mut pixels = wanted.chunks_exact(3).zip(after.data.chunks_exact(3));
    let pixel = pixels.position(|(wanted, found)| {
        let mut channels = wanted.iter().zip(found);
        channels.any(|(wanted, found)| wanted.abs_diff(*found) > most)
    })?;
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
    converts_within(0, what, input, to)
}

/// The same, where a channel of a pixel may be off by `most` levels.
#[track_caller]
fn converts_within(
    most: u8,
    what: &str,
    input: &[u8],
    to: DeviceSpace,
) -> (Document, RecolourReport) {
    let what = format!("{what} to {to:?}");
    let before = Document::open(input.to_vec()).expect("it opens");
    let (after, report) = recoloured(&what, input, to);
    let pictures = renders(&before).into_iter().zip(renders(&after));
    for (page, (before, after)) in pictures.enumerate() {
        assert!(ink(&before) > 100, "{what}: page {page} draws something");
        assert_eq!(
            first_other(&before, &after, to, most),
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

/// The plates of the first page of `document` that are of no process colour, by their names.
fn spots_of(document: &Document) -> Vec<(Vec<u8>, Vec<u8>)> {
    let page = document.page(0).expect("a page");
    let plates = page.separations(&SeparationOptions::default()).plates;
    let spots = plates
        .into_iter()
        .filter(|plate| plate.kind == PlateKind::Spot);
    spots.map(|plate| (plate.name, plate.tints)).collect()
}

/// **What is painted in a colorant stays on its plate** (8.6.6.4, 8.6.6.5) as it is stated:
/// in one, in more, and by an index among such; and what stands for it where there is no plate
/// is of the space asked for. That is read in what the resources had its space be, also where
/// that goes.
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
        let before = spots_of(&Document::open(input.clone()).expect("it opens"));
        let names: Vec<&[u8]> = before.iter().map(|(name, _)| &name[..]).collect();
        assert_eq!(names, [&b"Spot"[..], b"One", b"Two"]);
        for to in TARGETS {
            let (after, report) = converts_within(1, "colorants", &input, to);
            let is_of_it = to == DeviceSpace::Rgb;
            assert_eq!(report.colorants, if is_of_it { 0 } else { 3 }, "{to:?}");
            assert_eq!((report.colours, report.left), (0, vec![]), "{to:?}");
            assert_eq!(report.deviation, 0.0, "{to:?}");
            assert_eq!(content(&after, 4), words(page.as_bytes()), "{to:?}");
            assert!(spots_of(&after) == before, "{to:?}: other plates");
        }
    }
}

/// **What stands for a colorant is converted wherever a space leads to it**: of an image, one
/// that is an index among such, one in the content; of a shading; of what an uncoloured pattern
/// is painted in; and by itself in what the attributes of others say of it. A space that many
/// name is one still.
#[test]
fn what_stands_for_a_colorant_is_converted_wherever_it_is_named() {
    let ends = "/Domain [0 1] /C0 [0 0 0 0] /C1 [.2 .8 .6 0]";
    let spot = format!("[/Separation /Spot /DeviceCMYK << /FunctionType 2 {ends} /N 1 >>]");
    let two = "[/DeviceN [/Spot /Other] /DeviceCMYK 6 0 R         << /Subtype /DeviceN /Colorants << /Spot 5 0 R >> >>]";
    let eight = "/ColorSpace 5 0 R /BitsPerComponent 8";
    let index = "/ColorSpace [/Indexed 5 0 R 3 <0055AAFF>] /BitsPerComponent 2";
    let own = "/Resources << /ColorSpace << /Of 5 0 R /Two 12 0 R >> >>";
    let more = [
        spot.into_bytes(),
        streamed(4, 2, 4, "", b"{ exch .5 mul exch dup .25 mul 0 }"),
        image(eight, &scattered(128)),
        image(index, &scattered(32)),
        axial("5 0 R", &ramp(&[0.1], &[0.9], 1.0)).into_bytes(),
        cell(2, "/Resources << >>", "0 0 5 10 re f"),
        form(
            own,
            "/Of cs .7 scn 0 0 20 20 re f /Two cs .6 .4 scn 20 0 20 20 re f",
        ),
        two.as_bytes().to_vec(),
    ];
    let resources = "/ColorSpace << /Spot 5 0 R /On [/Pattern 5 0 R] >>         /Pattern << /Cell 10 0 R >> /Shading << /Sh0 9 0 R >>         /XObject << /Im0 7 0 R /Im1 8 0 R /Fm 11 0 R >>";
    let inline = "BI /W 2 /H 2 /BPC 8 /CS /Spot /F /AHx ID 20 60 A0 E0> EI";
    let page = format!(
        "{} {} {} q 40 0 0 40 4 100 cm {inline} Q /On cs .8 /Cell scn 100 100 40 40 re f          q 1 0 0 1 100 150 cm /Fm Do Q",
        picture("Im0", 0),
        picture("Im1", 1),
        paints("Sh0", 14)
    );
    let input = document(resources, &page, &more);
    let before = spots_of(&Document::open(input.clone()).expect("it opens"));
    for (to, name) in [
        (DeviceSpace::Gray, &b"DeviceGray"[..]),
        (DeviceSpace::Rgb, b"DeviceRGB"),
    ] {
        let (after, report) = converts_within(1, "what stands for a colorant", &input, to);
        assert_eq!((report.colours, report.left), (0, vec![]), "{to:?}");
        // The spot, both, the pattern's and the palette's.
        assert_eq!(report.colorants, 4, "{to:?}");
        // Two are images and one a shading that name another space.
        assert_eq!((report.images, report.shadings), (2, 1), "{to:?}");
        assert!(spots_of(&after) == before, "{to:?}: other plates");
        let editor = after.editor();
        let family = editor.intern(b"Separation");
        let of = editor.intern(name);
        let is_one = |num: &u32| {
            let object = editor.get(at(*num));
            let items = object.as_ref().and_then(Object::as_array).unwrap_or(&[]);
            items.first() == Some(&Object::Name(family)) && items[2] == Object::Name(of)
        };
        let every = 1..=after.cos().max_object_number();
        assert_eq!(every.filter(is_one).count(), 1, "{to:?}");
        assert_eq!(content(&after, 4), words(page.as_bytes()), "{to:?}");
    }
}

/// **And for each intent that has it look otherwise**, where that is what a profile says: of
/// what is painted in it, of an image and of one in the content, and of a colour that was set
/// before the intent changed.
#[test]
fn what_stands_for_a_colorant_is_converted_for_each_intent() {
    let tint = ramp(&[1.0, 1.0, 1.0], &[0.2, 0.7, 0.4], 1.0);
    let more = [
        raw_stream("/N 3", &intent_lut_profile()),
        format!("[/Separation /Spot [/ICCBased 5 0 R] {tint}]").into_bytes(),
        image("/ColorSpace 6 0 R /BitsPerComponent 8", &scattered(128)),
    ];
    let resources = "/ColorSpace << /Spot 6 0 R >> /XObject << /Im0 7 0 R >>";
    let inline = "BI /W 1 /H 1 /BPC 8 /CS /Spot /F /AHx ID 90> EI";
    let drawn = |at: u32| {
        let up = 50 * at;
        let more = format!("q 20 0 0 20 40 {up} cm {inline} Q");
        format!("0 {up} 30 30 re f q 100 0 0 40 80 {up} cm /Im0 Do Q {more}")
    };
    let page = format!(
        "/Spot cs .6 scn {} /Perceptual ri {} .9 scn {} /RelativeColorimetric ri {}",
        drawn(0),
        drawn(1),
        drawn(2),
        drawn(3)
    );
    let input = document(resources, &page, &more);
    for to in [DeviceSpace::Gray, DeviceSpace::Cmyk] {
        let (after, report) = converts_within(1, "intents of a colorant", &input, to);
        assert_eq!((report.colorants, report.left), (2, vec![]), "{to:?}");
        assert!(report.deviation <= 0.5, "{to:?}: {}", report.deviation);
        let stated = content(&after, 4);
        let spaces = stated.split(' ').filter(|word| *word == "cs").count();
        assert_eq!(spaces, 3, "{to:?}: {stated}");
    }
}

/// What a `/DeviceN` says that each of its colorants is by itself (Table 71) is converted
/// where the space it is of is one already; one that is no `/Separation` says nothing.
#[test]
fn what_a_colorant_is_by_itself_is_converted() {
    let tint = "<< /FunctionType 2 /Domain [0 1] /C0 [0 0 0 0] /C1 [.2 .8 .6 0] /N 1 >>";
    let more = [
        format!("[/Separation /Spot /DeviceCMYK {tint}]").into_bytes(),
        b"[/DeviceN [/Spot] /DeviceRGB << /FunctionType 2 /Domain [0 1] /C0 [1 1 1] \
            /C1 [.8 .2 .4] /N 1 >> << /Colorants << /Spot 5 0 R /Whole 6 0 R >> >>]"
            .to_vec(),
    ];
    let page = "/All cs 1 scn 0 0 90 90 re f";
    let input = document(
        "/ColorSpace << /All [/Indexed 6 0 R 1 <00FF>] >>",
        page,
        &more,
    );
    let (after, report) = converts("what a colorant is", &input, DeviceSpace::Rgb);
    assert_eq!((report.colorants, report.left), (2, vec![]));
    let editor = after.editor();
    let name = |name: &str| editor.intern(name.as_bytes());
    let within = |object: &Object, at: usize| {
        let items = editor.resolve(object).as_array().map(<[Object]>::to_vec);
        items.expect("a space")[at].clone()
    };
    let entry = |object: &Object, key: &str| {
        let object = editor.resolve(object);
        let dict = object.as_dict().expect("a dictionary");
        dict.get(name(key)).cloned().expect("an entry")
    };
    let resources = entry(&Object::Ref(at(3)), "Resources");
    let space = entry(&entry(&resources, "ColorSpace"), "All");
    let colorants = entry(&within(&within(&space, 1), 4), "Colorants");
    let spot = entry(&colorants, "Spot");
    assert_eq!(within(&spot, 2), Object::Name(name("DeviceRGB")));
    assert_eq!(within(&spot, 1), Object::Name(name("Spot")));
    assert_eq!(entry(&colorants, "Whole"), Object::Ref(at(6)));
}

/// What no table comes near to stays, and is said to: many colorants into what a profile says.
#[test]
fn what_stands_for_too_many_colorants_stays() {
    let names: Vec<String> = (0..14).map(|at| format!("/Spot{at}")).collect();
    let tint = format!("{{ {} }}", "pop ".repeat(11));
    let space = format!("[/DeviceN [{}] [/ICCBased 5 0 R] 6 0 R]", names.join(" "));
    let more = [
        raw_stream("/N 3", &intent_lut_profile()),
        streamed(4, 14, 3, "", tint.as_bytes()),
        space.into_bytes(),
    ];
    let page = format!("/Many cs {} scn 0 0 90 90 re f", ".4 ".repeat(14));
    let input = document("/ColorSpace << /Many 7 0 R >>", &page, &more);
    let (_, report) = recoloured("many colorants", &input, DeviceSpace::Gray);
    let left = ColourLeft {
        within: at(7),
        why: WhyLeft::TooLarge,
    };
    assert_eq!((report.colorants, report.left), (0, vec![left]));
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

/// **An appearance that brings no resources is converted in those of its page** (12.5.5,
/// 7.8.3), once for each meaning that its names have: one that three pages show, whose space
/// is another on the last two, on one of which the annotation is no object of its own.
#[test]
fn an_appearance_that_brings_no_resources_is_converted_in_those_of_its_page() {
    let page = |space: &str, annotation: &str| {
        format!(
            "<< /Type /Page /Parent 2 0 R /Annots [{annotation}] \
             /Resources << /ColorSpace << /Own /{space} >> >> >>"
        )
        .into_bytes()
    };
    let stamp = "<< /Type /Annot /Subtype /Stamp /Rect [20 20 180 180] /AP << /N 8 0 R >> >>";
    let content = "/Own cs .5 .25 .75 .125 scn 0 0 100 200 re f .1 .2 .9 rg 100 0 100 200 re f";
    let input = raw_pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 3 /Kids [3 0 R 4 0 R 5 0 R] /MediaBox [0 0 200 200] >>".to_vec(),
        page("DeviceRGB", "6 0 R"),
        page("DeviceCMYK", "7 0 R"),
        page("DeviceCMYK", stamp),
        stamp.as_bytes().to_vec(),
        stamp.as_bytes().to_vec(),
        form("", content),
    ]);
    for to in TARGETS {
        let (after, report) = converts("an appearance on three pages", &input, to);
        assert_eq!(report.left, [], "{to:?}");
        let shown = |num: u32, keys: &str| stated_under(&after, num, keys);
        assert_eq!(shown(6, "AP"), "<</N 8 0 R>>", "{to:?}");
        let other = shown(7, "AP");
        assert_ne!(other, "<</N 8 0 R>>", "{to:?}");
        assert!(shown(5, "Annots").contains(&other), "{to:?}: {other}");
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
        "/Spot",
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
        "/Spot",
        "[/I /RGB 1 <204060A0C0E0>]",
        "/Nope",
    ]);
    let patterns = one_of(&["/Cell", "/Shape", "/Ramp", "/Dye", "/Nope"]);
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
        2 => component().prop_map(|of| format!("/OnSpot cs {of} /Shape scn")),
        2 => component().prop_map(|of| format!("/Spot cs {of} scn")),
        3 => one_of(&["/Pattern cs /Ramp scn", "/Pattern cs /Dye scn", "/Pattern CS /Dye SCN"])
            .prop_map(String::from),
        3 => (components(0, 3), patterns, one_of(&["scn", "SCN"]))
            .prop_map(|(components, name, operator)| {
                format!("{} {name} {operator}", components.join(" "))
            }),
        3 => (0..5u32, 0..5u32, one_of(&["/Shade", "/Even", "/Nope"])).prop_map(|(x, y, name)| {
            format!("q {} {} 30 20 re W n {name} sh Q", 20 * x, 20 * y)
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
/// the glyphs `a` and `b` of a Type 3 font. All but the glyphs name three images too, and
/// shadings of one colour each, which is of whole levels.
fn everything(streams: &[String]) -> Vec<u8> {
    let [page, first, second, cells @ .., one, other] = streams else {
        panic!("a stream for each");
    };
    let [coloured, uncoloured] = cells else {
        panic!("a stream for each");
    };
    // Whatever there is of it, it is one of two colours that are drawn as they are.
    let even = |colour: &str| {
        format!("<< /FunctionType 2 /Domain [0 1] /C0 [{colour}] /C1 [{colour}] /N 1 >>")
    };
    let tint = format!(
        "<< /FunctionType 3 /Domain [0 1] /Bounds [.4] /Encode [0 1 0 1] /Functions [{} {}] >>",
        even("0 .2 0 0"),
        even(".2 .4 .6 0")
    );
    let spot = format!("[/Separation /Spot /DeviceCMYK {tint}]");
    let spaces = |default: &str, own: &str| {
        format!(
            "/ColorSpace << {default} {CALIBRATED} /On [/Pattern /DeviceRGB] /Spot {spot} \
             /OnSpot [/Pattern {spot}] /Of [/Indexed /DeviceRGB 1 <204060A0C0E0>] /Own {own} >> \
             /ExtGState << /Plain << >> >>"
        )
    };
    let of_one = |space: &str, colour: &[f64]| axial(space, &ramp(colour, colour, 1.0));
    let through = |shading: &str| format!("<< /PatternType 2 /Shading {shading} >>");
    let cells = format!(
        "/Pattern << /Cell 7 0 R /Shape 8 0 R /Ramp 16 0 R /Dye {} >> /Font << /T3 9 0 R >> \
         /Shading << /Shade 15 0 R /Even {} >>",
        through("15 0 R"),
        of_one("/DeviceGray", &[0.6]),
    );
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
        of_one("/DeviceRGB", &[0.8, 0.4, 0.2]).into_bytes(),
        through(&of_one("/DeviceCMYK", &[0.0, 0.5, 0.25, 0.2])).into_bytes(),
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
            let other = first_other(&drawn, &renders(&after).remove(0), to, 0);
            let is_held = other.is_none() || !report.left.is_empty();
            prop_assert!(is_held, "{to:?}: {other:?}: {}", content(&after, 4));
            let mut editor = after.editor();
            let again = recolour::apply(&mut editor, &options).expect("it recolours");
            // A form that draws itself is written without that, and what was stated for it
            // is then of no use.
            let found = again.colours + again.images + again.shadings + again.colorants;
            prop_assert!(found == 0, "{to:?}: {}", content(&after, 4));
        }
    }
}

/// **The output intents go where they are to** (14.11.5), those of the document and those of a
/// page, and the profiles with them that nothing else names; and stay where nothing is said.
#[test]
fn output_intents_go_where_they_are_to() {
    let intent = |of: u32| {
        format!(
            "<< /Type /OutputIntent /S /GTS_PDFX /OutputConditionIdentifier (Custom) \
             /DestOutputProfile {of} 0 R >>"
        )
    };
    let catalog = format!(
        "<< /Type /Catalog /Pages 2 0 R /OutputIntents [{} 7 0 R] >>",
        intent(5)
    );
    let input = raw_pdf(&[
        catalog.into_bytes(),
        b"<< /Type /Pages /Count 2 /Kids [3 0 R 9 0 R] /MediaBox [0 0 200 200] >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /Contents 4 0 R /OutputIntents 8 0 R /Resources \
            << /ColorSpace << /Of [/ICCBased 6 0 R] >> >> >>"
            .to_vec(),
        raw_stream(
            "",
            b".2 .4 .6 0 k 0 0 90 90 re f /Of cs 1 0 0 scn 90 90 90 90 re f",
        ),
        raw_stream("/N 4", &cmyk_profile()),
        raw_stream("/N 3", &rgb_profile()),
        intent(5).into_bytes(),
        format!("[{}]", intent(6)).into_bytes(),
        b"<< /Type /Page /Parent 2 0 R /Resources << >> >>".to_vec(),
    ]);
    let before = Document::open(input.clone()).expect("it opens");
    let stated = |document: &Document| {
        let pages = document.pages();
        let of_pages = pages.iter().map(|page| page.output_intents().len());
        (
            document.output_intents().len(),
            of_pages.collect::<Vec<_>>(),
        )
    };
    assert_eq!(stated(&before), (2, vec![1, 0]));
    let drawn = renders(&before).remove(0);
    for (remove_output_intents, left, profiles) in
        [(false, (2, vec![1, 0]), 2), (true, (0, vec![0, 0]), 1)]
    {
        let mut editor = before.editor();
        let options = RecolourOptions {
            remove_output_intents,
            ..RecolourOptions::to(DeviceSpace::Rgb)
        };
        let report = recolour::apply(&mut editor, &options).expect("it recolours");
        let holders = report
            .written
            .iter()
            .filter(|object| [1, 3].contains(&object.num));
        let went = [0, 3][usize::from(remove_output_intents)];
        assert_eq!((report.colours, report.output_intents), (1, went));
        assert_eq!(holders.count(), [0, 2][usize::from(remove_output_intents)]);
        let saved = editor.save(&WriteOptions {
            garbage_collect: true,
            ..WriteOptions::default()
        });
        let after = rewritten("output intents", &input, saved);
        assert_eq!(stated(&after), left);
        let is_profile = |num: &u32| {
            let object = after.editor().get(at(*num));
            let key = after.editor().intern(b"N");
            object
                .is_some_and(|object| object.as_dict().is_some_and(|dict| dict.get(key).is_some()))
        };
        let every = 1..=after.cos().max_object_number();
        assert_eq!(every.filter(is_profile).count(), profiles);
        let again = first_other(&drawn, &renders(&after).remove(0), DeviceSpace::Rgb, 0);
        assert_eq!(again, None);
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

/// **A JPEG 2000 image of the colours that its file states is converted from those** (7.4.9),
/// even to the space whose components a luminance coding gives, and is of the space after.
#[test]
fn a_jpeg_2000_file_is_converted_from_its_own_colours() {
    let of = |channels: u16, space: u32| {
        let coded = codestream(channels, 8, &scattered(128 * usize::from(channels)));
        image(
            "/Filter /JPXDecode",
            &jp2(&coded, SIDES, (channels, 8), space, Last::Colour),
        )
    };
    // T.801, Table M.25: grey, CMY, YCCK, CIELab, sYCC and YCbCr(1).
    let images = [
        of(1, 17),
        of(3, 11),
        of(4, 13),
        of(3, 14),
        of(3, 18),
        of(3, 1),
    ];
    let input = showing("", images.len(), &images);
    let before = Document::open(input.clone()).expect("it opens");
    for to in TARGETS {
        let (after, report) = recoloured("files' own colours", &input, to);
        assert_eq!(report.left, [], "{to:?}");
        // The grey one stays in grey.
        let stay = usize::from(to == DeviceSpace::Gray);
        assert_eq!(report.images, images.len() - stay, "{to:?}");
        for num in (5 + stay as u32..).take(images.len() - stay) {
            let is = after.image_samples(at(num)).expect("its samples");
            assert_eq!(family(is.color_space.as_ref(), is.components), to, "{num}");
        }
        assert!(apart(&before, &after, to) <= 1, "{to:?}");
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

/// The operators that paint the shading `name` over the square `at` of a page of [`shaded`],
/// 24 points a side, which is a unit a side to it.
fn paints(name: &str, at: usize) -> String {
    let (left, up) = (4 + at % 7 * 28, 4 + at / 7 * 28);
    format!("q 24 0 0 24 {left} {up} cm 0 0 1 1 re W n /{name} sh Q ")
}

/// A page that paints each of `shadings` over a square of its own, as `/Sh0` and on.
fn shaded(resources: &str, shadings: &[String], more: &[Vec<u8>]) -> Vec<u8> {
    let all = shadings.iter().enumerate();
    let named: String = all.map(|(at, one)| format!("/Sh{at} {one} ")).collect();
    let each = 0..shadings.len();
    let page: String = each.map(|at| paints(&format!("Sh{at}"), at)).collect();
    document(&format!("/Shading << {named} >> {resources}"), &page, more)
}

fn array(values: &[f64]) -> String {
    let values: Vec<String> = values.iter().map(f64::to_string).collect();
    format!("[{}]", values.join(" "))
}

/// The function that goes from one colour to another (7.10.3).
fn ramp(first: &[f64], last: &[f64], n: f64) -> String {
    let (first, last) = (array(first), array(last));
    format!("<< /FunctionType 2 /Domain [0 1] /C0 {first} /C1 {last} /N {n} >>")
}

/// Two functions one after the other (7.10.4), the second backwards.
fn stitched(first: &str, second: &str) -> String {
    format!(
        "<< /FunctionType 3 /Domain [0 1] /Functions [{first} {second}] /Bounds [.3] \
         /Encode [0 1 1 0] >>"
    )
}

/// The shading from the left of the square to the right, or from its middle out.
fn axial(space: &str, function: &str) -> String {
    let coords = "/ShadingType 2 /Coords [0 0 1 0]";
    format!("<< {coords} /ColorSpace {space} /Function {function} /Extend [true true] >>")
}

fn radial(space: &str, function: &str) -> String {
    let coords = "/ShadingType 3 /Coords [.5 .5 0 .5 .5 .75]";
    format!("<< {coords} /ColorSpace {space} /Function {function} /Extend [true true] >>")
}

/// The components in `to` of the colour that this light is (8.6.4).
fn stated_exactly(to: DeviceSpace, [red, green, blue]: [f64; 3]) -> Vec<f64> {
    let lightest = red.max(green).max(blue);
    let ink = |light: f64| {
        if lightest > 0.0 {
            1.0 - light / lightest
        } else {
            0.0
        }
    };
    match to {
        DeviceSpace::Gray => vec![0.3 * red + 0.59 * green + 0.11 * blue],
        DeviceSpace::Rgb => vec![red, green, blue],
        DeviceSpace::Cmyk => vec![ink(red), ink(green), ink(blue), 1.0 - lightest],
    }
}

fn space_of(space: DeviceSpace) -> ColorSpace {
    match space {
        DeviceSpace::Gray => ColorSpace::DeviceGray,
        DeviceSpace::Rgb => ColorSpace::DeviceRgb,
        DeviceSpace::Cmyk => ColorSpace::DeviceCmyk,
    }
}

fn image_space(space: DeviceSpace) -> (&'static str, ImageSpace) {
    match space {
        DeviceSpace::Gray => ("/DeviceGray", ImageSpace::DeviceGray),
        DeviceSpace::Rgb => ("/DeviceRGB", ImageSpace::DeviceRgb),
        DeviceSpace::Cmyk => ("/DeviceCMYK", ImageSpace::DeviceCmyk),
    }
}

/// What `dict` says under `key`.
fn said(document: &Document, dict: &Dict, key: &str) -> Object {
    let editor = document.editor();
    let value = editor.resolve_key(dict, editor.intern(key.as_bytes()));
    Object::clone(&value)
}

/// The numbers of the array that it has there, and those by twos.
fn numbers_in(document: &Document, dict: &Dict, key: &str) -> Vec<f64> {
    let value = said(document, dict, key);
    let items = value.as_array().unwrap_or_default().iter();
    items
        .map(|item| item.as_number().expect("a number"))
        .collect()
}

fn pairs_in(document: &Document, dict: &Dict, key: &str) -> Vec<(f64, f64)> {
    let numbers = numbers_in(document, dict, key);
    let pairs = numbers.chunks_exact(2);
    pairs.map(|pair| (pair[0], pair[1])).collect()
}

/// The function that `object` is (7.10), of those that a recolouring writes.
fn function(document: &Document, object: &Object) -> Function {
    let read = document.editor().resolve(object);
    let dict = read.as_dict().expect("a function's dictionary");
    let value = |key: &str| said(document, dict, key);
    let numbers = |key: &str| numbers_in(document, dict, key);
    let pairs = |key: &str| pairs_in(document, dict, key);
    let data = || {
        let stream = object.as_objref().expect("a stream is an object");
        document.cos().stream_decoded(stream).expect("it decodes")
    };
    let domain = pairs("Domain");
    match value("FunctionType").as_int() {
        Some(0) => Function::Sampled {
            domain,
            range: pairs("Range"),
            size: numbers("Size")
                .into_iter()
                .map(|size| size as usize)
                .collect(),
            bits: value("BitsPerSample").as_int().expect("bits") as u32,
            encode: pairs("Encode"),
            decode: pairs("Decode"),
            samples: data().to_vec(),
        },
        Some(2) => Function::Exponential {
            domain: domain[0],
            c0: numbers("C0"),
            c1: numbers("C1"),
            n: value("N").as_number().expect("an exponent"),
        },
        Some(3) => {
            let functions = value("Functions");
            let functions = functions.as_array().expect("functions").iter();
            Function::Stitching {
                domain: domain[0],
                functions: functions.map(|piece| function(document, piece)).collect(),
                bounds: numbers("Bounds"),
                encode: pairs("Encode"),
            }
        }
        Some(4) => Function::PostScript {
            domain,
            range: pairs("Range"),
            program: parse_postscript(&data()).expect("a program"),
        },
        other => panic!("a function of type {other:?}"),
    }
}

/// The inputs that a function of one has samples for, or every hundredth where it has none.
fn sampled_at(function: &Function) -> Vec<f64> {
    match function {
        Function::Sampled { domain, size, .. } => {
            let ((first, last), steps) = (domain[0], size[0] - 1);
            let place = |at: usize| first + (last - first) * at as f64 / steps as f64;
            (0..=steps).map(place).collect()
        }
        Function::Stitching {
            domain,
            functions,
            bounds,
            encode,
        } => {
            let ends: Vec<f64> = bounds.iter().copied().chain([domain.1]).collect();
            let mut first = domain.0;
            let mut places = Vec::new();
            for ((piece, encode), last) in functions.iter().zip(encode).zip(ends) {
                let rise = (last - first) / (encode.1 - encode.0);
                let inside = sampled_at(piece).into_iter();
                places.extend(inside.map(|at| first + (at - encode.0) * rise));
                first = last;
            }
            places
        }
        _ => (0..=100).map(|at| f64::from(at) / 100.0).collect(),
    }
}

/// Whether `function` gives what samples say.
fn is_sampled(function: &Function) -> bool {
    match function {
        Function::Stitching { functions, .. } => functions.iter().all(is_sampled),
        function => matches!(function, Function::Sampled { .. }),
    }
}

/// The shading `/Sh{at}` of the page of `document`: the object that it is, where it is one, and
/// what that says.
fn shading_of(document: &Document, at_: usize) -> (Option<ObjRef>, Dict) {
    let editor = document.editor();
    let resources = editor.page_resources(at(3)).expect("its resources");
    let shadings = said(document, &resources, "Shading");
    let shadings = shadings.as_dict().expect("its shadings");
    let name = editor.intern(format!("Sh{at_}").as_bytes());
    let shading = shadings.get(name).expect("a shading");
    let dict = editor.resolve(shading);
    let dict = dict.as_dict().expect("a dictionary").clone();
    (shading.as_objref(), dict)
}

/// The function of that shading.
fn function_of(document: &Document, at_: usize) -> Function {
    let (_, shading) = shading_of(document, at_);
    let key = document.editor().intern(b"Function");
    function(document, shading.get(key).expect("a function"))
}

/// Calibrated spaces and one of L*a*b* as a shading states them, and as they are reckoned.
fn calibrated() -> [(&'static str, ColorSpace); 3] {
    let white = [0.9505, 1.0, 1.089];
    let matrix = [
        0.4124, 0.2126, 0.0193, 0.3576, 0.7152, 0.1192, 0.1805, 0.0722, 0.9505,
    ];
    let gamma = [2.2, 1.0, 1.8];
    [
        (
            "[/CalRGB << /WhitePoint [.9505 1 1.089] /Gamma [2.2 1 1.8] /Matrix [.4124 .2126 \
             .0193 .3576 .7152 .1192 .1805 .0722 .9505] >>]",
            ColorSpace::CalRgb {
                white,
                gamma,
                matrix,
            },
        ),
        (
            "[/CalGray << /WhitePoint [.9505 1 1.089] /Gamma 1.4 >>]",
            ColorSpace::CalGray { white, gamma: 1.4 },
        ),
        (
            "[/Lab << /WhitePoint [.9505 1 1.089] /Range [-100 100 -100 100] >>]",
            ColorSpace::Lab {
                range: [-100.0, 100.0, -100.0, 100.0],
            },
        ),
    ]
}

/// ED-06a.3's exit test. **Where what is between two colours is, in the space asked for,
/// between what those are there, a shading is what the ends of its functions come to**, and is
/// drawn to the byte as one whose ends the test has converted. **Any other is what its
/// function is at each of the samples it has then**, and at every place one that a calculator
/// gives; between those it is off by no more than is said.
#[test]
fn shadings_convert() {
    // Greys, light whose lightest is the same, and inks with as much black.
    let straight: [(DeviceSpace, [&[f64]; 3]); 3] = [
        (DeviceSpace::Gray, [&[0.1], &[0.9], &[0.35]]),
        (
            DeviceSpace::Rgb,
            [&[0.9, 0.2, 0.1], &[0.1, 0.9, 0.7], &[0.2, 0.4, 0.9]],
        ),
        (
            DeviceSpace::Cmyk,
            [
                &[0.1, 0.8, 0.3, 0.2],
                &[0.9, 0.0, 0.2, 0.2],
                &[0.4, 0.4, 0.0, 0.2],
            ],
        ),
    ];
    for (from, colours) in straight {
        let (named, space) = image_space(from);
        let shadings = |space: &str, of: &dyn Fn(&[f64]) -> Vec<f64>| {
            let [a, b, c] = colours.map(of);
            let two = stitched(&ramp(&a, &b, 1.0), &ramp(&c, &b, 2.0));
            [
                axial(space, &ramp(&a, &b, 1.0)),
                radial(space, &ramp(&b, &c, 1.0)),
                axial(space, &ramp(&a, &c, 2.5)),
                axial(space, &two),
                radial(space, &two),
            ]
        };
        let input = shaded("", &shadings(named, &<[f64]>::to_vec), &[]);
        for to in TARGETS {
            let (after, report) = converts_within(1, "shadings", &input, to);
            assert_eq!(report.left, []);
            if to == from {
                assert_eq!(report, RecolourReport::default());
                continue;
            }
            let by_hand = |colour: &[f64]| stated_exactly(to, light_of(&space, colour));
            let wanted = shaded("", &shadings(image_space(to).0, &by_hand), &[]);
            let wanted = Document::open(wanted).expect("it opens");
            assert_eq!(
                (report.shadings, report.deviation),
                (5, 0.0),
                "{from:?} to {to:?}"
            );
            assert!(
                pictures(&after) == pictures(&wanted),
                "{from:?} to {to:?}: another picture"
            );
        }
    }

    // Colours whose light goes no straight way to that of another, in each space.
    let profiles = [rgb_profile(), intent_lut_profile(), cmyk_profile()];
    let mut others: Vec<(String, ColorSpace)> = calibrated()
        .map(|(named, space)| (named.to_owned(), space))
        .to_vec();
    others.push(("/DeviceRGB".to_owned(), ColorSpace::DeviceRgb));
    others.push(("/DeviceCMYK".to_owned(), ColorSpace::DeviceCmyk));
    others.extend((5..).zip(&profiles).map(|(object, profile)| {
        let transforms = Transforms::compile_bytes(profile).expect("a profile");
        let space = ColorSpace::Icc {
            components: transforms.inputs(),
            transforms: Arc::new(transforms),
        };
        (format!("[/ICCBased {object} 0 R]"), space)
    }));
    let profiles: Vec<Vec<u8>> = profiles
        .iter()
        .zip([3, 3, 4])
        .map(|(profile, count)| raw_stream(&format!("/N {count}"), profile))
        .collect();
    for (named, space) in others {
        let [first, last]: [&[f64]; 2] = match (&space, space.components()) {
            (ColorSpace::Lab { .. }, _) => [&[20.0, 90.0, -40.0], &[95.0, -80.0, 60.0]],
            (_, 1) => [&[0.05], &[0.95]],
            (_, 3) => [&[0.02, 0.9, 0.4], &[0.6, 0.1, 0.95]],
            _ => [&[0.1, 0.8, 0.3, 0.9], &[0.9, 0.0, 0.2, 0.05]],
        };
        let stated = [ramp(first, last, 1.0), ramp(last, first, 3.0)];
        let shadings = [
            axial(&named, &stated[0]),
            radial(&named, &stated[1]),
            axial(&named, &stitched(&stated[0], &stated[1])),
        ];
        let input = shaded("", &shadings, &profiles);
        let before = Document::open(input.clone()).expect("it opens");
        // No calculator can reckon what a profile does.
        let is_exact = !matches!(space, ColorSpace::Icc { .. });
        for to in TARGETS {
            let (after, report) = converts_within(1, &named, &input, to);
            assert_eq!(report.left, []);
            if report.shadings == 0 {
                // It is of the space asked for, or has the components that has.
                continue;
            }
            assert_eq!(report.shadings, 3);
            for at in 0..3 {
                let [was, is] = [&before, &after].map(|document| function_of(document, at));
                let off = |input: f64| {
                    let conversion = Conversion::default();
                    let light = space.to_unrounded_light_in(&was.eval(&[input]), conversion);
                    let wanted = stated_exactly(to, light);
                    let pairs = wanted.into_iter().zip(is.eval(&[input]));
                    pairs.fold(0.0, |far: f64, (wanted, found)| {
                        far.max((wanted - found).abs())
                    })
                };
                for input in sampled_at(&is) {
                    let off = 65_535.0 * off(input);
                    assert!(off < 0.6, "{named} {at} to {to:?} at {input}: {off}");
                }
                let has_samples = is_sampled(&is);
                assert_eq!(has_samples, !is_exact, "{named} {at} to {to:?}: {is:?}");
            }
            assert!(
                report.deviation <= 0.5,
                "{named} to {to:?}: {}",
                report.deviation
            );
            assert_eq!(report.deviation == 0.0, is_exact, "{named} to {to:?}");
        }
    }
}

/// A function that is a stream (7.10.2, 7.10.5), of `inputs` between 0 and 1.
fn streamed(kind: u32, inputs: usize, outputs: usize, entries: &str, data: &[u8]) -> Vec<u8> {
    let ranges = |count: usize| "0 1 ".repeat(count);
    let (domain, range) = (ranges(inputs), ranges(outputs));
    let entries = format!("/FunctionType {kind} /Domain [{domain}] /Range [{range}] {entries}");
    raw_stream(&entries, data)
}

/// **Whatever gives a shading its colours**: a table and a calculator, one function for each
/// component, and one of two inputs that gives a colour to every point.
#[test]
fn shadings_of_every_function_convert() {
    let calculator = b"{ dup .4 lt { 2 mul .3 exch } { .9 exch .5 mul } ifelse 2 copy mul }";
    let of_ink = b"{ dup dup .5 mul exch 1 exch sub .2 3 -1 roll .8 mul }";
    let over = b"{ 2 copy add 2 div }";
    let functions = [
        streamed(
            0,
            1,
            3,
            "/Size [5] /BitsPerSample 8",
            b"\x10\xF0\x20\x80\x00\xC0\xFF\xFF\x00\x00\x30\x60\x90\xA0\xE0",
        ),
        // Read from its end, with samples of twelve bits that stand for half as much.
        streamed(
            0,
            1,
            4,
            "/Size [3] /BitsPerSample 12 /Encode [2 0] /Decode [0 .5 0 1 .5 1 0 .5]",
            &scattered(18),
        ),
        streamed(4, 1, 3, "", calculator),
        streamed(4, 1, 4, "", of_ink),
        streamed(4, 2, 3, "", over),
        streamed(0, 2, 3, "/Size [3 2] /BitsPerSample 4", &scattered(9)),
        streamed(4, 1, 1, "", b"{ 360 mul sin 2 div .5 add }"),
    ];
    let of_one = |first: f64, last: f64, n: f64| ramp(&[first], &[last], n);
    let one_each = |third: &str| {
        let (red, green) = (of_one(0.1, 0.9, 1.0), of_one(0.8, 0.2, 2.0));
        format!("[{red} {green} {third}]")
    };
    let plane = |space: &str, function: &str| {
        format!("<< /ShadingType 1 /ColorSpace {space} /Function {function} >>")
    };
    let [light, _, _] = calibrated();
    let shadings = [
        axial("/DeviceRGB", "5 0 R"),
        axial("/DeviceCMYK", "6 0 R"),
        radial("/DeviceRGB", "7 0 R"),
        radial("/DeviceCMYK", "8 0 R"),
        plane("/DeviceRGB", "9 0 R"),
        plane("/DeviceRGB", "10 0 R"),
        axial("/DeviceRGB", &one_each(&of_one(0.3, 0.6, 1.0))),
        // A calculator among them, and a table.
        axial("/DeviceRGB", &one_each("11 0 R")),
        axial(
            "/DeviceRGB",
            &stitched("5 0 R", &ramp(&[1.0; 3], &[0.2; 3], 1.0)),
        ),
        axial(light.0, "7 0 R"),
        plane(light.0, "9 0 R"),
        axial(light.0, "5 0 R"),
        axial("/DeviceGray", "11 0 R"),
    ];
    let input = shaded("", &shadings, &functions);
    for to in TARGETS {
        let (_, report) = converts_within(1, "functions of every kind", &input, to);
        assert_eq!(report.left, [], "{to:?}");
        let already = match to {
            DeviceSpace::Gray => 1,
            DeviceSpace::Rgb => 10,
            DeviceSpace::Cmyk => 2,
        };
        assert_eq!(report.shadings, shadings.len() - already, "{to:?}");
        assert!(report.deviation <= 0.5, "{to:?}: {}", report.deviation);
    }
}

/// Bits from the highest of each byte, as the vertices of a mesh are packed.
#[derive(Default)]
struct Bits {
    data: Vec<u8>,
    taken: usize,
}

impl Bits {
    fn push(&mut self, value: u32, bits: usize) {
        for bit in (0..bits).rev() {
            if self.taken % 8 == 0 {
                self.data.push(0);
            }
            let last = self.data.last_mut().expect("a byte");
            *last |= ((value >> bit & 1) as u8) << (7 - self.taken % 8);
            self.taken += 1;
        }
    }

    fn align(&mut self) {
        self.taken = self.taken.next_multiple_of(8);
    }
}

/// A mesh over the unit square, of `kind` and in `space`, whose vertices have the bytes of
/// `colours` by `components`: a flag of two bits, and coordinates of twelve. What follows the
/// first of its patches, and some of its triangles, goes on from an edge of what is before.
fn mesh(kind: u32, space: &str, components: usize, colours: &[u8], entries: &str) -> Vec<u8> {
    let mut colours = colours.iter();
    let mut bits = Bits::default();
    let point = |bits: &mut Bits, (x, y): (f64, f64)| {
        for value in [x, y] {
            bits.push((value * 4095.0).round() as u32, 12);
        }
    };
    let mut colour = |bits: &mut Bits| {
        for value in colours.by_ref().take(components) {
            bits.push(u32::from(*value), 8);
        }
    };
    match kind {
        4 => {
            for (flag, at) in [
                (0, (0.0, 0.0)),
                (0, (1.0, 0.0)),
                (0, (0.0, 1.0)),
                (1, (1.0, 1.0)),
            ] {
                bits.push(flag, 2);
                point(&mut bits, at);
                colour(&mut bits);
                bits.align();
            }
        }
        5 => {
            for at in 0..9u32 {
                let place = (f64::from(at % 3) / 2.0, f64::from(at / 3) / 2.0);
                point(&mut bits, place);
                colour(&mut bits);
            }
        }
        _ => {
            // Up the left edge of the left half, over the top, down the right one and back, by
            // sixths of the square; and from there on over the right half.
            let around = [
                (0.0, 0.0),
                (0.0, 2.0),
                (0.0, 4.0),
                (0.0, 6.0),
                (1.0, 6.0),
                (2.0, 6.0),
                (3.0, 6.0),
                (3.0, 4.0),
                (3.0, 2.0),
                (3.0, 0.0),
                (2.0, 0.0),
                (1.0, 0.0),
            ];
            let on = [
                (4.0, 0.0),
                (5.0, 0.0),
                (6.0, 0.0),
                (6.0, 2.0),
                (6.0, 4.0),
                (6.0, 6.0),
                (5.0, 6.0),
                (4.0, 6.0),
            ];
            // One of type 7 has points of its own within.
            let within = [
                [(1.0, 2.0), (1.0, 4.25), (2.0, 4.0), (2.0, 1.75)],
                [(4.0, 4.25), (4.0, 1.75), (5.0, 2.0), (5.0, 4.0)],
            ];
            for (flag, edge, within, corners) in
                [(0, &around[..], within[0], 4), (2, &on[..], within[1], 2)]
            {
                bits.push(flag, 2);
                let own = within.iter().take(if kind == 7 { 4 } else { 0 });
                for (x, y) in edge.iter().chain(own) {
                    point(&mut bits, (x / 6.0, y / 6.0));
                }
                (0..corners).for_each(|_| colour(&mut bits));
                bits.align();
            }
        }
    }
    let ranges = match space.contains("/Lab") {
        true => "20 90 -50 50 -50 50".to_owned(),
        false => "0 1 ".repeat(components),
    };
    let entries = format!(
        "/ShadingType {kind} /ColorSpace {space} /BitsPerCoordinate 12 /BitsPerComponent 8 \
         /BitsPerFlag 2 /VerticesPerRow 3 /Decode [0 1 0 1 {ranges}] {entries}"
    );
    raw_stream(&entries, &bits.data)
}

/// What paints the shading `/Sh0` over nearly all of the page.
const LARGE: &str = "120 0 0 120 4 4 cm 0 0 1 1 re W n /Sh0 sh";

/// The mesh of the shading `/Sh0` of the page of `document`, in `space`.
fn mesh_of(document: &Document, space: &ColorSpace) -> Mesh {
    let (stream, dict) = shading_of(document, 0);
    let stream = stream.expect("a stream is an object");
    let data = document.cos().stream_decoded(stream).expect("it decodes");
    let number = |key: &str| said(document, &dict, key).as_int().unwrap_or(0);
    let params = MeshParams {
        kind: number("ShadingType"),
        bits_per_coordinate: number("BitsPerCoordinate") as u32,
        bits_per_component: number("BitsPerComponent") as u32,
        bits_per_flag: number("BitsPerFlag") as u32,
        decode: pairs_in(document, &dict, "Decode"),
        vertices_per_row: number("VerticesPerRow") as u32,
        components: space.components(),
    };
    read_mesh(&params, &data, space.clone(), None).expect("a mesh")
}

/// Every place that `mesh` states, and every colour.
fn stated_by(mesh: &Mesh) -> (Vec<(f64, f64)>, Vec<&[f64]>) {
    let patches = mesh.patches.iter();
    let points = patches
        .clone()
        .flat_map(|patch| patch.points.iter().flatten());
    let corners = patches.flat_map(|patch| patch.corners.chunks_exact(mesh.components));
    (
        mesh.positions.iter().chain(points).copied().collect(),
        mesh.values
            .chunks_exact(mesh.components)
            .chain(corners)
            .collect(),
    )
}

/// **A mesh has at each vertex what its colour there comes to**, and keeps its geometry to the
/// bit where what is between two of them is between what those come to. Where it is not, its
/// triangles and its patches are divided until it nearly is.
#[test]
fn meshes_convert() {
    let one_black: Vec<u8> = scattered(36)
        .into_iter()
        .enumerate()
        .map(|(at, value)| if at % 4 == 3 { 51 } else { value })
        .collect();
    let [light, _, lab] = calibrated();
    // Each with the spaces that what is between two of its colours is between those in.
    let spaces = [
        (
            "/DeviceGray",
            ColorSpace::DeviceGray,
            scattered(36),
            &TARGETS[..],
        ),
        (
            "/DeviceRGB",
            ColorSpace::DeviceRgb,
            scattered(36),
            &TARGETS[..1],
        ),
        (
            "/DeviceCMYK",
            ColorSpace::DeviceCmyk,
            one_black,
            &TARGETS[..],
        ),
        ("/DeviceCMYK", ColorSpace::DeviceCmyk, scattered(36), &[]),
        (light.0, light.1, scattered(36), &[]),
        (lab.0, lab.1, scattered(36), &[]),
    ];
    for (named, space, colours, straight) in spaces {
        let kinds = if straight.is_empty() { 5..=6 } else { 4..=7 };
        for kind in kinds {
            let what = format!("a mesh of type {kind} in {named}");
            let stream = mesh(kind, named, space.components(), &colours, "");
            let input = document("/Shading << /Sh0 5 0 R >>", LARGE, &[stream]);
            let before = Document::open(input.clone()).expect("it opens");
            let was = mesh_of(&before, &space);
            for to in TARGETS {
                // A patch that is not even within is drawn as flat pieces, which are others of
                // each it is divided into.
                let most = if kind == 7 { 2 } else { 1 };
                let (after, report) = converts_within(most, &what, &input, to);
                assert_eq!(report.left, [], "{what} to {to:?}");
                // One of light or of grey is of the space with as many components.
                let is_of_it = space.components() == space_of(to).components();
                if is_of_it && !matches!(space, ColorSpace::Lab { .. }) {
                    assert_eq!(report, RecolourReport::default());
                    continue;
                }
                assert_eq!(report.shadings, 1);
                let is = mesh_of(&after, &space_of(to));
                let off = report.deviation;
                if !straight.contains(&to) {
                    assert!((1e-6..=0.5).contains(&off), "{what} to {to:?}: {off}");
                    assert!(
                        is.triangles.len() + is.patches.len()
                            > was.triangles.len() + was.patches.len(),
                        "{what} to {to:?} is divided"
                    );
                    continue;
                }
                assert!(off < 1e-6, "{what} to {to:?}: {off}");
                let ((places, colours), (now, stated)) = (stated_by(&was), stated_by(&is));
                assert_eq!((is.kind, &is.triangles), (was.kind, &was.triangles));
                assert_eq!(places, now, "{what} to {to:?}");
                for (colour, stated) in colours.into_iter().zip(stated) {
                    let light = space.to_unrounded_light_in(colour, Conversion::default());
                    let wanted = stated_exactly(to, light);
                    let pairs = wanted.into_iter().zip(stated);
                    let off = pairs.map(|(wanted, found)| (wanted - found).abs());
                    let off = 65_535.0 * off.fold(0.0, f64::max);
                    assert!(off < 0.6, "{what} to {to:?}: {off}");
                }
            }
        }
    }
}

/// **A mesh whose vertices have no colours of their own keeps its data**: those of one with a
/// function choose among what that gives, and those of a palette among what it holds.
#[test]
fn a_mesh_keeps_its_data_where_another_says_its_colours() {
    let colours = ramp(&[0.9, 0.2, 0.1], &[0.1, 0.7, 0.8], 1.0);
    let by_function = format!("/Function {colours}");
    let palette = "[/Indexed /DeviceRGB 255 7 0 R]";
    for kind in 4..=7 {
        let meshes = [
            mesh(kind, "/DeviceRGB", 1, &scattered(9), &by_function),
            // One colour to a triangle: what is between two that a palette holds is a third.
            mesh(kind, palette, 1, &[90; 9], ""),
            raw_stream("", &scattered(768)),
        ];
        let paints = "q 80 0 0 80 4 4 cm 0 0 1 1 re W n /Sh0 sh Q \
            q 80 0 0 80 88 4 cm 0 0 1 1 re W n /Sh1 sh Q";
        let input = document("/Shading << /Sh0 5 0 R /Sh1 6 0 R >>", paints, &meshes);
        let before = Document::open(input.clone()).expect("it opens");
        for to in TARGETS {
            let what = format!("a mesh of type {kind} without colours");
            let (after, report) = converts_within(1, &what, &input, to);
            assert_eq!(report.left, []);
            if to == DeviceSpace::Rgb {
                assert_eq!(report, RecolourReport::default());
                continue;
            }
            assert_eq!(report.shadings, 2);
            for object in [5, 6] {
                let [was, is] = [&before, &after].map(|document| {
                    let data = document.cos().stream_raw(at(object)).expect("its data");
                    data.to_vec()
                });
                assert!(was == is, "{object} 0 R to {to:?}: other data");
            }
            let [_, (_, dict)] = [0, 1].map(|at| shading_of(&after, at));
            let space = said(&after, &dict, "ColorSpace");
            let space = space.as_array().expect("a palette");
            let of = after.editor().intern(&image_space(to).0.as_bytes()[1..]);
            assert_eq!(space[1], Object::Name(of));
        }
    }
}

/// From one colour to another with as light a channel, which goes straight in every space.
fn even_ramp() -> String {
    ramp(&[0.9, 0.2, 0.1], &[0.1, 0.9, 0.7], 1.0)
}

/// How many objects of `document` are shadings.
fn shadings_in(document: &Document) -> usize {
    let editor = document.editor();
    let kind = editor.intern(b"ShadingType");
    let is_one = |num: &u32| {
        let object = editor.get(at(*num));
        object.is_some_and(|object| {
            object
                .as_dict()
                .is_some_and(|dict| dict.get(kind).is_some())
        })
    };
    (1..=document.cos().max_object_number())
        .filter(is_one)
        .count()
}

/// **A shading is converted wherever it is painted**: by `sh`, and through a pattern that fills
/// or strokes, on the page, in a form, in a cell and in a glyph; named, or written where it is.
/// One that all of them name stays one.
#[test]
fn a_shading_is_converted_wherever_it_is_painted() {
    let shading = axial("/DeviceRGB", &even_ramp());
    let through = |shading: &str| {
        format!("<< /PatternType 2 /Matrix [200 0 0 200 0 0] /Shading {shading} >>")
    };
    let own = |more: &str| {
        let shadings = format!("/Shading << /Sh 10 0 R {more} >>");
        format!("/Resources << {shadings} /Pattern << /P 11 0 R >> >>")
    };
    let paint =
        |name: &str, left: u32| format!("q 24 0 0 24 {left} 4 cm 0 0 1 1 re W n /{name} sh Q ");
    let filled = "/Pattern cs /P scn 60 4 40 24 re f ";
    let more = [
        form(
            &own(&format!("/Own {shading}")),
            &format!("{}{}{filled}", paint("Sh", 4), paint("Own", 32)),
        ),
        form("", &format!("{}{filled}", paint("Sh", 4))),
        type_3(9, 1, &own("")),
        cell(1, &own(""), "q 10 0 0 10 0 0 cm 0 0 1 1 re W n /Sh sh Q"),
        raw_stream("", b"10 0 d0 q 10 0 0 10 0 0 cm 0 0 1 1 re W n /Sh sh Q"),
        shading.clone().into_bytes(),
        through("10 0 R").into_bytes(),
    ];
    let resources = format!(
        "/Shading << /Sh 10 0 R /Own {shading} >> /XObject << /Fa 5 0 R /Fb 6 0 R >> \
         /Pattern << /P 11 0 R /Q {} /Cell 8 0 R >> /Font << /T3 7 0 R >>",
        through(&shading)
    );
    let page = format!(
        "{}{}{filled} /Pattern CS 8 w /Q SCN 104 16 m 144 16 l S /Cell scn 148 4 40 24 re f \
         q 1 0 0 1 0 40 cm /Fa Do Q q 1 0 0 1 0 80 cm /Fb Do Q \
         BT /T3 2 Tf 4 120 Td (a) Tj ET",
        paint("Sh", 4),
        paint("Own", 32),
    );
    let input = document(&resources, &page, &more);
    let there = shadings_in(&Document::open(input.clone()).expect("it opens"));
    for to in TARGETS {
        let (after, report) = converts_within(1, "shadings", &input, to);
        assert_eq!((report.left, report.deviation), (vec![], 0.0), "{to:?}");
        // The one that all name, those that the page and the form have in their resources, and
        // that of the pattern there.
        let wanted = if to == DeviceSpace::Rgb { 0 } else { 4 };
        assert_eq!(report.shadings, wanted, "{to:?}");
        assert_eq!(shadings_in(&after), there, "{to:?}");
        for num in [4, 5, 6, 9] {
            let [before, after] = [input.clone(), after.cos().bytes().to_vec()]
                .map(|bytes| content(&Document::open(bytes).expect("it opens"), num));
            assert_eq!(before, after, "{to:?}: {num} 0 R names them as it did");
        }
    }
}

/// **A shading is converted for each way it is painted**, once where it comes to the same: in a
/// default space of the page and in none of a form, and in each intent that its space has
/// colours of its own for, be it `ri` or a graphics state that selects it, and after the
/// pattern was set that paints it.
#[test]
fn a_shading_is_converted_for_each_way_it_is_painted() {
    let profile = raw_stream("/N 3", &intent_lut_profile());
    let shading = |space: &str| axial(space, &even_ramp()).into_bytes();
    let names = "/Shading << /A 6 0 R /B 7 0 R >>";
    let more = [
        profile,
        shading("/DeviceRGB"),
        shading("[/ICCBased 5 0 R]"),
        b"<< /PatternType 2 /Matrix [200 0 0 200 0 0] /Shading 7 0 R >>".to_vec(),
        form(
            &format!("/Resources << {names} >>"),
            &format!("{}{}", paints("A", 14), paints("B", 15)),
        ),
    ];
    let resources = format!(
        "{names} /Pattern << /P 8 0 R >> /XObject << /Fm 9 0 R >> \
         /ColorSpace << {} >> /ExtGState << /Whole << /RI /Saturation >> >>",
        CALIBRATED.replace("/Light", "/DefaultRGB")
    );
    let page = format!(
        "{}{}/Fm Do q /Perceptual ri {} Q q /Whole gs {} Q /RelativeColorimetric ri {}\
         /Pattern cs /P scn 4 100 40 20 re f /Perceptual ri 50 100 40 20 re f \
         /RelativeColorimetric ri 100 100 40 20 re f 100 130 40 20 re f \
         /P scn /Perceptual ri /P scn 50 130 40 20 re f",
        paints("A", 0),
        paints("B", 1),
        paints("B", 2),
        paints("B", 3),
        paints("B", 4),
    );
    let input = document(&resources, &page, &more);
    for (to, wanted) in [
        // The first in either space, and the second in three intents.
        (DeviceSpace::Gray, 5),
        (DeviceSpace::Cmyk, 5),
        // The first is what it was by the default of the page.
        (DeviceSpace::Rgb, 1),
    ] {
        let (_, report) = converts_within(1, "ways to paint", &input, to);
        assert_eq!((report.shadings, report.left), (wanted, vec![]), "{to:?}");
        assert!(report.deviation <= 0.5, "{to:?}: {}", report.deviation);
    }
}

/// **What a shading states beside its function is of its space too**, and a function that two
/// have the same colours of is written once.
#[test]
fn a_shading_is_whole_in_its_space() {
    let backed = |function: &str| {
        let shading = axial("/DeviceRGB", function);
        shading.replace("<< /ShadingType", "<< /Background [.9 .2 .1] /ShadingType")
    };
    let calculator = streamed(4, 1, 3, "", b"{ dup .5 mul exch dup .3 }");
    let shadings = [backed("5 0 R"), backed("5 0 R"), backed(&even_ramp())];
    let input = shaded("", &shadings, &[calculator]);
    for to in [DeviceSpace::Gray, DeviceSpace::Cmyk] {
        let (after, report) = converts_within(1, "shadings with a background", &input, to);
        assert_eq!((report.shadings, report.deviation), (3, 0.0), "{to:?}");
        let backgrounds = [0, 1, 2].map(|at| {
            let (_, dict) = shading_of(&after, at);
            numbers_in(&after, &dict, "Background")
        });
        let wanted = stated_exactly(to, [0.9, 0.2, 0.1]);
        for background in backgrounds {
            let pairs = background.iter().zip(&wanted);
            let off = pairs.fold(0.0, |far: f64, (is, wanted)| far.max((is - wanted).abs()));
            assert_eq!(background.len(), wanted.len());
            assert!(off < 1e-9, "{to:?}: {background:?} is {wanted:?}");
        }
        let functions = [0, 1].map(|at| {
            let (_, dict) = shading_of(&after, at);
            dict.get(after.editor().intern(b"Function")).cloned()
        });
        assert!(matches!(functions[0], Some(Object::Ref(_))));
        assert_eq!(functions[0], functions[1], "{to:?}");
    }
}

/// **What stays is as it was**: a shading in a colorant that the space asked for stands for;
/// and, which is said, one whose function is not read, and one that no table comes near to.
#[test]
fn a_shading_that_stays_is_said_to() {
    let spot = "[/Separation /Spot /DeviceCMYK << /FunctionType 2 /Domain [0 1] \
        /C0 [0 0 0 0] /C1 [0 1 1 0] /N 1 >>]";
    let profile = raw_stream("/N 3", &intent_lut_profile());
    let noise = b"{ 3600000000 mul sin abs dup dup }";
    let light = "[/ICCBased 5 0 R]";
    let broken = raw_stream(
        "/FunctionType 4 /Domain [0 1] /Range [0 1 0 1 0 1]",
        b"{ dup",
    );
    let functions = [profile, streamed(4, 1, 3, "", noise), broken];
    let shadings = [
        axial(spot, &ramp(&[0.2], &[0.9], 1.0)),
        axial(light, "6 0 R"),
        axial("/DeviceRGB", "7 0 R"),
        // It gives nothing to be a colour of.
        "<< /ShadingType 2 /Coords [0 0 1 0] /ColorSpace /DeviceRGB >>".to_owned(),
        axial("/DeviceRGB", &even_ramp()),
    ];
    let mut objects = functions.to_vec();
    objects.extend(shadings.iter().map(|shading| shading.clone().into_bytes()));
    let named: Vec<String> = (8..13).map(|num| format!("{num} 0 R")).collect();
    let input = shaded("", &named, &objects);
    let before = Document::open(input.clone()).expect("it opens");
    let written = |document: &Document, num| {
        let mut out = Vec::new();
        let object = document.editor().get(at(num)).expect("an object");
        let names = document.cos().names_table();
        write_object(&mut out, &object, names);
        String::from_utf8_lossy(&out).into_owned()
    };
    for to in [DeviceSpace::Gray, DeviceSpace::Cmyk] {
        let (after, report) = recoloured("shadings that stay", &input, to);
        let left = |num, why| ColourLeft {
            within: at(num),
            why,
        };
        assert_eq!(
            report.left,
            [
                left(9, WhyLeft::TooLarge),
                left(10, WhyLeft::Unread),
                left(11, WhyLeft::Unread)
            ],
            "{to:?}"
        );
        let stays = if to == DeviceSpace::Cmyk {
            8..12
        } else {
            9..12
        };
        assert_eq!(report.shadings, 5 - stays.len(), "{to:?}");
        for num in stays {
            assert_eq!(
                written(&before, num),
                written(&after, num),
                "{to:?}: {num} 0 R"
            );
        }
    }
}
