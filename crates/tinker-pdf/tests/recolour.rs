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
use tinker_pdf::{Bitmap, Document, DocumentEditor, ObjRef, RenderOptions, WriteOptions};
use tinker_pdf_content::filter::Operations;
use tinker_pdf_content::Token;
use tinker_pdf_cos::{Object, Resolve};

mod render_support;
mod written_support;
use render_support::{ink, raw_pdf, raw_stream};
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
    let page = format!("<< /Type /Page /Parent 2 0 R /Contents 4 0 R {entries} >>");
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] /MediaBox [0 0 200 200] >>".to_vec(),
        page.into_bytes(),
        raw_stream("", content.as_bytes()),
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

/// **What brings no resources has those of what names it**, in which it can name nothing
/// new: the cell of a pattern that names one of the page's has its colours converted, but
/// those of an uncoloured pattern there, whose space would be another.
#[test]
fn what_brings_no_resources_is_converted_in_those_around_it() {
    let resources = "/ColorSpace << /Own /DeviceRGB /On [/Pattern /DeviceRGB] >> \
        /Pattern << /Cell 5 0 R /Shape 6 0 R /Mixed 7 0 R >>";
    let page = |pattern: &str| {
        let page = format!("/Pattern cs /{pattern} scn 0 0 180 180 re f");
        let more = [
            cell(1, "", "/Own cs .9 .2 .1 scn 0 0 5 10 re f"),
            cell(2, "", "0 0 5 5 re f"),
            cell(1, "", "/On cs .9 .2 .1 /Shape scn 0 0 5 10 re f"),
        ];
        document(resources, &page, &more)
    };
    for to in TARGETS {
        let (_, report) = converts("a cell", &page("Cell"), to);
        let is_other = to != DeviceSpace::Rgb;
        let borrowed = ColourLeft {
            within: at(7),
            why: WhyLeft::Borrowed,
        };
        let left: &[ColourLeft] = if is_other { &[borrowed] } else { &[] };
        assert_eq!(report.left, left, "{to:?}");
    }
    assert_eq!(
        ColourLeft {
            within: at(7),
            why: WhyLeft::Borrowed
        }
        .to_string(),
        "7 0 R keeps its colours: it brings no resources to name others in"
    );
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
        2 => (0..5u32, 0..5u32).prop_map(|(x, y)| {
            format!("BT /T3 1 Tf {} {} Td (ab) Tj ET", 20 * x, 20 * y)
        }),
    ]
}

/// A document whose page is the first of `streams` and draws the rest: two forms, of which
/// the second brings resources with a default of its own, the cells of two patterns, and
/// the glyphs `a` and `b` of a Type 3 font.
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
        let forms = "/XObject << /X 5 0 R /Y 6 0 R >>";
        format!("{} {forms} {cells}", spaces(default, own))
    };
    let of_its_own = |default: &str, own: &str| format!("/Resources << {} >>", named(default, own));
    let grey = "/DefaultGray [/CalGray << /WhitePoint [.9505 1 1.089] /Gamma 1.4 >>]";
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
            prop_assert!(again.colours == 0, "{to:?}: {}", content(&after, 4));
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
