//! ED-05: text to outlines.
//!
//! A glyph filled in one colour is painted from a mask that stands on sixteenths
//! of a pixel, of an em square on steps of a 256th, and a path stands where it is
//! (`docs/features/editing.md`, "Text to outlines"). The fixtures put their glyphs
//! where the two are one, and stroke with more than the least a stroke is drawn
//! with, so that a page and its conversion are the same picture to the byte.

use std::sync::Arc;

use proptest::prelude::*;
use tinker_pdf::outline_text::{self, OutlineOptions, OutlineReport, TextLeft, WhyLeft};
use tinker_pdf::{
    Bitmap, Document, DocumentEditor, FontProvider, ObjRef, OpenOptions, RenderOptions,
    SimpleFontProvider, WriteOptions,
};
use tinker_pdf_content::filter::Operations;
use tinker_pdf_cos::Object;

mod render_support;
mod type1_support;
mod written_support;
use render_support::{curvy_font, curvy_font_objects, ink, raw_pdf, raw_stream, same_picture};
use type1_support::{n, rect, CLOSEPATH, ENDCHAR, HLINETO, HSBW, RLINETO, RMOVETO, VLINETO};
use written_support::rewritten;

fn at(num: u32) -> ObjRef {
    ObjRef::new(num, 0)
}

/// The page of every fixture but for its resources: 200 points a side, its content
/// object 4.
const PAGE: &str = "/Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R";

/// Resources that name the font of every fixture.
const FONT: &str = "/Resources << /Font << /F0 5 0 R >> >>";

/// A document of [`PAGE`] with `entries`, whose content is `content`: `font` is
/// objects 5 to 7, and `more` 8 and on.
fn document(font: &[Vec<u8>], entries: &str, content: &str, more: &[Vec<u8>]) -> Vec<u8> {
    pages(&[&format!("{PAGE} {entries}")], font, content, more)
}

/// The same of several pages.
fn pages(pages: &[&str], font: &[Vec<u8>], content: &str, more: &[Vec<u8>]) -> Vec<u8> {
    raw_pdf(&objects(pages, font, content, more))
}

/// Its objects: the catalog, the page tree and the first page, whose others stand
/// after the last of `more`.
fn objects(pages: &[&str], font: &[Vec<u8>], content: &str, more: &[Vec<u8>]) -> Vec<Vec<u8>> {
    let next = 5 + font.len() + more.len();
    let kids: Vec<String> = (next..next + pages.len() - 1)
        .map(|num| format!(" {num} 0 R"))
        .collect();
    let (count, kids) = (pages.len(), kids.concat());
    let page = |page: &&str| format!("<< {page} >>").into_bytes();
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        format!("<< /Type /Pages /Count {count} /Kids [3 0 R{kids}] >>").into_bytes(),
        page(&pages[0]),
        raw_stream("", content.as_bytes()),
    ];
    objects.extend_from_slice(font);
    objects.extend_from_slice(more);
    objects.extend(pages[1..].iter().map(page));
    objects
}

/// A form of the size of the page, or something else that is a stream of content.
fn form(entries: &str, content: &str) -> Vec<u8> {
    let entries = format!("/Subtype /Form /BBox [0 0 200 200] {entries}");
    raw_stream(&entries, content.as_bytes())
}

/// A Type 1 program of a ring, `A`, and a wedge, `B`, both of curves, on an em of
/// 1000 units and each 640 wide. It has no glyph for anything else.
fn type_1() -> type1_support::Program {
    const RRCURVETO: u8 = 8;
    let curve = |by: [i32; 6]| [n(&by), vec![RRCURVETO]].concat();
    let ring = [
        n(&[0, 640]),
        vec![HSBW],
        n(&[600, 350]),
        vec![RMOVETO],
        curve([0, 154, -126, 126, -154, 0]),
        curve([-154, 0, -126, -126, 0, -154]),
        curve([0, -154, 126, -126, 154, 0]),
        curve([154, 0, 126, 126, 0, 154]),
        vec![CLOSEPATH],
        // Out of it, the other way round.
        n(&[-130, 0]),
        vec![RMOVETO],
        curve([0, -83, -67, -67, -83, 0]),
        curve([-83, 0, -67, 67, 0, 83]),
        curve([0, 83, 67, 67, 83, 0]),
        curve([83, 0, 67, -67, 0, -83]),
        vec![CLOSEPATH, ENDCHAR],
    ];
    let wedge = [
        n(&[0, 640]),
        vec![HSBW],
        n(&[40, 0]),
        vec![RMOVETO],
        n(&[500, 60]),
        vec![RLINETO],
        curve([20, 300, -180, 333, -480, 307]),
        vec![CLOSEPATH, ENDCHAR],
    ];
    let glyphs = [("A", ring.concat()), ("B", wedge.concat())];
    type1_support::program(&glyphs, &[], &[(65, "A"), (66, "B")])
}

/// A font of the descriptor object 6 is, every character `width` wide.
fn font_of_width(width: u32) -> Vec<u8> {
    let widths = vec![width.to_string(); 96].join(" ");
    let encoding = "/FirstChar 32 /LastChar 127 /Encoding /WinAnsiEncoding";
    format!(
        "<< /Type /Font /Subtype /Type1 /BaseFont /Fixture {encoding} /Widths [{widths}] \
         /FontDescriptor 6 0 R >>"
    )
    .into_bytes()
}

/// The three objects of a simple font whose descriptor names `program`, every
/// character `width` wide.
fn simple_font(width: u32, key: &str, program: Vec<u8>) -> Vec<Vec<u8>> {
    vec![
        font_of_width(width),
        format!(
            "<< /Type /FontDescriptor /FontName /Fixture /Flags 32 /FontBBox [0 0 700 700] \
             /ItalicAngle 0 /Ascent 700 /Descent 0 /CapHeight 700 /StemV 80 /{key} 7 0 R >>"
        )
        .into_bytes(),
        program,
    ]
}

fn type_1_font() -> Vec<Vec<u8>> {
    simple_font(640, "FontFile", type1_support::font_file(&type_1()))
}

fn cff_font() -> Vec<Vec<u8>> {
    let made = tinker_pdf_font::type1_to_cff(&type_1().bytes).expect("a CFF program");
    simple_font(
        640,
        "FontFile3",
        raw_stream("/Subtype /Type1C", &made.program),
    )
}

fn renders(document: &Document) -> Vec<Bitmap> {
    let pages = 0..document.page_count();
    let page = |index| document.page(index).expect("a page");
    pages
        .map(|index| page(index).render(&RenderOptions::default()))
        .collect()
}

/// Whether anything in the file is a font or names one.
fn names_font(document: &Document) -> bool {
    let bytes = document.cos().bytes();
    bytes.windows(5).any(|here| here == b"/Font")
}

fn text(document: &Document) -> String {
    let pages = 0..document.page_count();
    let page = |index| document.page(index).expect("a page");
    pages.map(|index| page(index).text().plain_text()).collect()
}

/// `input` with every page of it converted by `options`: what a save of it opens
/// as, and what the conversion reports.
fn converted_by(what: &str, input: &[u8], options: &OutlineOptions) -> (Document, OutlineReport) {
    let document = Document::open(input.to_vec()).expect("it opens");
    converted_in(what, input, document.editor(), options)
}

/// The same of what `editor` holds, which is of `input`.
fn converted_in(
    what: &str,
    input: &[u8],
    mut editor: DocumentEditor,
    options: &OutlineOptions,
) -> (Document, OutlineReport) {
    let report = outline_text::apply(&mut editor, options).expect("it converts");
    let saved = editor.save(&WriteOptions {
        garbage_collect: true,
        ..WriteOptions::default()
    });
    let handed = written_support::Handed::from(saved).with_copies(editor.copies());
    (rewritten(what, input, handed), report)
}

/// The conversion of `input`, which draws the same and holds no text any more, and
/// how many glyphs are outlines.
#[track_caller]
fn converts(what: &str, input: &[u8]) -> (Document, usize) {
    let before = Document::open(input.to_vec()).expect("it opens");
    let (after, report) = converted_by(what, input, &OutlineOptions::default());
    assert_eq!(report.left, [], "{what}");
    assert_eq!(text(&after), "", "{what}");
    for (before, after) in renders(&before).into_iter().zip(renders(&after)) {
        assert!(ink(&before) > 100, "{what} draws something");
        same_picture(before, after, what);
    }
    (after, report.outlined)
}

/// A page of `shown`, four glyphs, filled, stroked and both, set upright, scaled and
/// raised, and turned, on whole pixels and between them.
fn in_every_mode(shown: &str) -> String {
    let set = "BT /F0 25 Tf 10 5.0625 Td (four) Tj 50 Tz 5 Ts 1.5 Tc 1 0 0 1 90.5 0 Tm (four) Tj \
         100 Tz 0 Ts 0 Tc ET q 1 0 0 1 20 32 cm BT 12.5 0 0 12.5 0 0 Tm /F0 2 Tf (four) Tj ET Q \
         BT /F0 25 Tf .75 .5 -.5 .75 130 10 Tm (four) Tj ET";
    let modes = ["0 Tr", "2 w 1 Tr", "1.25 w 2 Tr"];
    let rows = (0..).zip(modes).map(|(row, mode)| {
        let up = 5 + 65 * row;
        format!("q .1 .3 .7 rg .8 .2 .1 RG {mode} 1 0 0 1 0 {up} cm {set} Q ")
    });
    rows.collect::<String>().replace("four", shown)
}

/// ED-05.1's exit test: a page of a TrueType, a CFF and a Type 1 font whose glyphs
/// are filled, stroked, and filled and stroked draws the same after its conversion,
/// and its text is gone.
#[test]
fn converted_pages_render_alike_and_hold_no_text() {
    let faces = [
        ("TrueType", curvy_font_objects(), ["!\"#$", "%&\"!"]),
        ("CFF", cff_font(), ["ABBA", "BABA"]),
        ("Type 1", type_1_font(), ["ABBA", "BABA"]),
    ];
    for (name, font, texts) in faces {
        for shown in texts {
            let input = document(&font, FONT, &in_every_mode(shown), &[]);
            let before = Document::open(input.clone()).expect("it opens");
            assert!(text(&before).contains(shown), "{name}: {}", text(&before));
            let (after, outlined) = converts(&format!("{name} {shown}"), &input);
            assert_eq!(outlined, 3 * 4 * 4, "{name}");
            // Its font went with its text.
            assert!(!names_font(&after), "{name}");
        }
    }
}

/// **What an editor holds goes by the names of its document**: one whose bytes are read
/// whole again, as the file's header stands further in, converts as any other once
/// something else was changed in it.
#[test]
fn a_changed_document_that_is_read_whole_again_converts() {
    let names = "/Resources << /Font << /F0 5 0 R /Fb 5 0 R >> /XObject << /Of 8 0 R >> >>";
    let shows = "BT /Fb 32 Tf 8 8 Td (A) Tj ET /Of Do BT /F0 32 Tf 104 8 Td (AB) Tj ET";
    let own = "/Resources << /ExtGState << /Fb << /ca .5 >> >> /Font << /Last 5 0 R >> >>";
    let of = form(own, "/Fb gs BT /Last 32 Tf 8 88 Td (BA) Tj ET");
    let input = document(&boxes(), names, shows, &[of]);
    let input = [&b"what stands before the header\n"[..], &input].concat();
    let before = Document::open(input.clone()).expect("it opens");
    let mut editor = before.editor();
    let note = editor.allocate();
    editor.put(note, Object::Int(0));
    let what = "a document read whole again";
    let (after, report) = converted_in(what, &input, editor, &OutlineOptions::default());
    assert_eq!((report.outlined, report.left), (5, vec![]));
    assert_eq!(text(&after), "");
    let [before, after] = [&before, &after].map(|document| renders(document).remove(0));
    assert!(ink(&before) > 100, "{what} draws something");
    same_picture(before, after, what);
}

/// ED-05.2's exit test: a page of the same fonts whose glyphs clip what follows them,
/// painted first in the three ways or not at all, draws the same after its conversion
/// and its text is gone: each text object clips by one path of its glyphs.
#[test]
fn clipping_text_becomes_a_clip_path() {
    let faces = [
        ("TrueType", curvy_font_objects(), "!\"#$"),
        ("CFF", cff_font(), "ABBA"),
        ("Type 1", type_1_font(), "BABA"),
    ];
    let page = |mode: u32, shown: &str| {
        let through = "0 .6 .2 rg 0 0 200 50 re f";
        let objects = [
            "BT /F0 45.5 Tf 8.3 9.7 Td (four) Tj ET",
            "BT /F0 60 Tf 50 Tz 12 Ts 6 3 Td (fo) Tj 100 Tz 0 Ts [(u) -300 (r)] TJ ET",
            "BT /F0 4 Tf 9 3 -3 9 20 5 Tm (four) Tj ET",
        ];
        let rows = (0..).zip(objects).map(|(row, object)| {
            let up = 5 + 65 * row;
            format!("q 1 0 0 1 0 {up} cm {object} {through} Q ")
        });
        let rows = rows.collect::<String>().replace("fo", &shown[..2]);
        let rows = rows
            .replace("(u)", &format!("({})", &shown[2..3]))
            .replace("(r)", &format!("({})", &shown[3..]))
            .replace("ur)", &format!("{})", &shown[2..]));
        format!("2 w .1 .3 .7 rg .8 .2 .1 RG {mode} Tr {rows} .5 g 190 190 10 10 re f")
    };
    for (name, font, shown) in faces {
        for mode in 4..=7 {
            let what = format!("{name}, {mode} Tr");
            let input = document(&font, FONT, &page(mode, shown), &[]);
            let before = Document::open(input.clone()).expect("it opens");
            assert!(text(&before).contains(shown), "{what}: {}", text(&before));
            let (after, outlined) = converts(&what, &input);
            assert_eq!(outlined, 3 * 4, "{what}");
            assert!(!names_font(&after), "{what}");
            let content = content(&after, 4);
            assert_eq!((count(&content, "W"), count(&content, "n")), (3, 3));
        }
    }
}

/// **What clips is each text object's own glyphs, from its `ET` on** (9.3.6): glyphs
/// with nothing to them clip everything away, those of a text object that no `ET` ends
/// nothing, and those shown in another space where they stood in that.
#[test]
fn a_text_object_clips_from_its_end_on() {
    let names = "/Resources << /Font << /F0 5 0 R /T3 8 0 R >> /ExtGState << \
        /Mask << /SMask << /S /Luminosity /G 10 0 R >> >> >> >>";
    let group = "/Group << /S /Transparency /CS /DeviceGray >>";
    let more = [
        format!(
            "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 9 9] /FontMatrix [1 0 0 1 0 0] {FONT} \
             /CharProcs << /a 9 0 R >> /Encoding << /Differences [97 /a] >> /FirstChar 97 \
             /LastChar 97 /Widths [0] >>"
        )
        .into_bytes(),
        raw_stream("", b"0 0 d0 BT /F0 16 Tf 40 0 Td (B) Tj ET 0 0 80 8 re f"),
        form(
            &format!("{FONT} {group}"),
            "1 g 0 0 200 200 re f BT /F0 32 Tf 1 0 0 1 0 0 Tm (B) Tj ET",
        ),
    ];
    let page = |content: &str| {
        let whole = format!("0 .6 .2 rg {content} 0 0 180 180 re f Q 180 180 20 20 re f");
        document(&boxes(), names, &whole, &more)
    };
    let painted = |document: &Document| {
        let picture = renders(document).remove(0);
        let green = |p: &&[u8]| p[0] == 0;
        picture.data.chunks_exact(3).filter(green).count() - 400
    };
    let object = |shown: &str| format!("BT /F0 32 Tf 7 Tr 20 20 Td {shown} ET");
    let (box_of, whole) = (32 * 32, 180 * 180);
    for (content, clips, area) in [
        // One after another they clip what is in both.
        (
            format!("q {} {}", object("(A) Tj"), object("(B) Tj")),
            2,
            box_of / 2,
        ),
        (
            format!("q {}", object("(A) Tj 48 40 Td (E) Tj")),
            1,
            box_of + box_of * 3 / 4,
        ),
        (format!("q {}", object("( ) Tj")), 1, 0),
        (format!("q {}", object("")), 0, whole),
        (
            "q q BT /F0 32 Tf 7 Tr 20 20 Td (A) Tj Q ET".into(),
            0,
            whole,
        ),
        (
            "q BT /F0 32 Tf 7 Tr 20 20 Td (A) Tj q ET Q".into(),
            1,
            whole,
        ),
        // Two spaces, both of them others than the one the clip is made in.
        (
            format!(
                "q {}",
                object("(A) Tj 2 0 0 2 8 9 cm (A) Tj .5 0 0 .5 3 4 cm")
            ),
            1,
            box_of * 5,
        ),
        // The group of a mask clips what it paints itself, and so does a form.
        (format!("q {}", object("(A) Tj /Mask gs")), 1, box_of),
    ] {
        let input = page(&content);
        let before = Document::open(input.clone()).expect("it opens");
        assert_eq!(painted(&before), area, "{content}");
        let (after, _) = converts(&content, &input);
        assert_eq!(count(&self::content(&after, 4), "W"), clips, "{content}");
    }
    // The group of the mask, which none of these sets, is converted by itself.
    let of_the_mask = 1;
    let outside = "/F0 32 Tf 7 Tr 1 0 0 1 20 20 cm (A) Tj ET";
    for (content, why) in [
        (object("(AC) Tj"), WhyLeft::NoOutline),
        (object("(A) Tj 9 i"), WhyLeft::Clips),
        (object("(A) Tj 9 i (A) Tj"), WhyLeft::Clips),
        (object("(A) Tj 60 60 m") + " 90 90 l", WhyLeft::InPath),
        (outside.to_string(), WhyLeft::Follows),
    ] {
        let input = page(&format!("q {content}"));
        let (_, report) = leaves(&content, &input, &[(3, why)]);
        assert_eq!(report.outlined, of_the_mask, "{content}");
    }
    // What stays and does not clip stays by itself.
    let content = "BT /F0 32 Tf 20 20 Td (C) Tj 7 Tr (A) Tj ET";
    let input = page(&format!("q {content}"));
    let (after, report) = leaves(content, &input, &[(3, WhyLeft::NoOutline)]);
    assert_eq!(report.outlined, 1 + of_the_mask);
    assert_eq!(count(&self::content(&after, 4), "W"), 1);
    // The glyphs of a Type 3 font do not clip, but what their procedures show does what
    // they draw next.
    let content = format!("q {}", object("/T3 1 Tf (a) Tj /F0 32 Tf (A) Tj"));
    let (after, outlined) = converts(&content, &page(&content));
    assert_eq!(outlined, 3 + of_the_mask);
    assert_eq!(count(&self::content(&after, 4), "W"), 1);
}

/// What the Type 3 fonts of [`type_3`] draw with, `/Form` an object of its own.
fn names(form: u32) -> String {
    format!(
        "/Resources << /Font << /F0 5 0 R /T3 8 0 R /T4 9 0 R >> \
         /XObject << /Form {form} 0 R /Image 14 0 R >> /Pattern << /Cell 12 0 R >> \
         /Shading << /Shade << /ShadingType 2 /ColorSpace /DeviceRGB /Coords [0 0 90 90] \
         /Function << /FunctionType 2 /Domain [0 1] /C0 [1 0 0] /C1 [0 0 1] /N 1 >> >> >> \
         /ExtGState << /Half << /ca .5 /CA .5 >> /Each << /TK false >> /Dark << /TR << \
         /FunctionType 2 /Domain [0 1] /C0 [1] /C1 [0] /N 1 >> >> \
         /Mask << /SMask << /S /Luminosity /G 13 0 R >> >> >> >>"
    )
}

/// Two Type 3 fonts whose letters from `a` on each run one of `procedures`, in an em of
/// a hundred units: `/T3`, which brings the resources it draws with, and `/T4`, which
/// draws with those of what shows it, that name another `/Form`. The objects 8 and on,
/// for a page of [`names`] of 11.
fn type_3(procedures: &[&str]) -> Vec<Vec<u8>> {
    let letters = || (b'a'..).map(char::from).zip(15..).take(procedures.len());
    let procs: String = letters()
        .map(|(letter, at)| format!(" /{letter} {at} 0 R"))
        .collect();
    let named: String = letters().map(|(letter, _)| format!(" /{letter}")).collect();
    let widths = "100 ".repeat(26);
    let font = |entries: &str| {
        let font = format!(
            "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 100 100] /FontMatrix [.01 0 0 .01 0 0] \
             /CharProcs <<{procs} >> /Encoding << /Differences [97{named}] >> /FirstChar 97 \
             /LastChar 122 /Widths [{widths}] {entries} >>"
        );
        font.into_bytes()
    };
    let cell = "/PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 9 9] /XStep 9 /YStep 9";
    let group = "/Group << /S /Transparency /CS /DeviceGray >>";
    let image = "/Subtype /Image /Width 2 /Height 1 /BitsPerComponent 8 /ColorSpace /DeviceGray";
    let mut objects = vec![
        font(&names(10)),
        font(""),
        form("", "0 .6 0 rg 10 10 50 50 re f 40 40 50 50 re S"),
        form("", "0 0 .6 rg 10 40 80 20 re f"),
        raw_stream(cell, b".8 0 .8 rg 0 0 5 9 re f"),
        form(group, ".5 g 0 0 50 200 re f 1 g 50 0 150 200 re f"),
        raw_stream(image, b"\x20\xc0"),
    ];
    let procedures = procedures.iter().map(|it| raw_stream("", it.as_bytes()));
    objects.extend(procedures);
    objects
}

/// What says how wide a glyph is that gives its shape alone (9.6.5).
const SHAPE: &str = "100 0 0 0 100 100 d1";

/// ED-05.3's exit test: a page of Type 3 fonts, with resources of their own and with
/// those of the page, whose glyphs are coloured and give their shape alone, draws the
/// same after its conversion, and its text is gone. What the procedures say stands where
/// the glyphs stood, at every size, turned, stretched and in every rendering mode, none
/// of which has an effect on them (9.3.6).
#[test]
fn type_3_glyphs_flatten() {
    let bits = "BI /W 8 /H 8 /IM true /F /AHx ID 3C42A58199A5423C> EI";
    let colours = "BI /W 2 /H 2 /CS /RGB /BPC 8 /F /AHx ID FF000000FF000000FFFFFF00> EI";
    let many: String = (0..400)
        .map(|i| format!("{} {i} 3 3 re f\n", i % 90))
        .collect();
    let procedures = [
        // Coloured, by two paints.
        "100 0 d0 1 .5 0 rg 5 5 60 70 re f 0 .4 .8 RG 6 w 20 20 m 90 80 l S",
        // A shape alone, whatever it says of a colour.
        &format!("{SHAPE} 1 0 0 rg /Pattern cs /Cell scn 9 9 75 75 re 30 30 30 30 re f*"),
        // Images: one of a bitmap font, one of colours, and one that has a name.
        &format!("{SHAPE} 80 0 0 80 10 10 cm {bits}"),
        &format!("100 0 d0 q 80 0 0 80 10 10 cm {colours} Q"),
        "100 0 d0 90 0 0 90 5 5 cm /Image Do",
        // A form, by each font's name for one, coloured and not.
        "100 0 d0 .9 .2 .2 RG 5 w /Form Do",
        &format!("{SHAPE} 5 w /Form Do /Dark gs 0 0 30 30 re f"),
        // What a state sets, a shading and a pattern.
        "100 0 d0 /Half gs 0 0 1 rg 0 0 70 70 re f",
        "100 0 d0 /Mask gs /Dark gs .2 .2 .8 rg 0 0 95 95 re f",
        "100 0 d0 q 5 50 90 40 re W n /Shade sh Q /Pattern cs /Cell scn 5 5 90 40 re f",
        // The glyph itself, which has no last run (8.10).
        "100 0 d0 .5 g 0 0 40 40 re f BT /T3 .5 Tf 40 40 Td (k) Tj ET",
        // More than is written out, and nothing.
        &format!("100 0 d0 0 .5 .5 rg {many}"),
        "100 0 d0",
    ];
    let shown = "BT 6 170.3 Td (abcdefg) Tj 1 Tr 0 -23.7 TD (jklmnza) Tj 3 Tr 50 Tz 3 Ts 2 Tc \
         (abcdefg) ' 7 Tr 1 Tw (jkl mnzb) Tj ET 100 Tz 0 Ts 0 Tc BT 163 170 Td (h) Tj 3 Tr \
         0 -24 Td (i) Tj ET";
    let page = format!(
        ".2 .6 .3 rg .7 .1 .1 RG /T3 22 Tf {shown} q 1 0 0 .7 3 -20 cm /T4 24 Tf {shown} Q \
         q .8 .3 -.3 .8 70 -20 cm 0 Tr /Pattern cs /Cell scn BT /T4 18.3 Tf 2 5 Td (abcdefg) Tj \
         /T3 21 Tf 0 -22 Td (jkl) Tj ET BT 70 -17 Td (hi) Tj ET Q"
    );
    let resources = names(11);
    let procedures: Vec<&str> = procedures.iter().map(|it| &**it).collect();
    let input = document(&boxes(), &resources, &page, &type_3(&procedures));
    let before = Document::open(input.clone()).expect("it opens");
    assert!(text(&before).contains("abcdefg"), "{}", text(&before));
    let (after, outlined) = converts("Type 3 glyphs", &input);
    // All but the one that draws nothing and the letters that have no procedure.
    assert_eq!(outlined, 2 * (2 * (7 + 4) + 2) + 7 + 3 + 2);
    assert!(!names_font(&after));
}

/// The image mask of a glyph of a bitmap font.
const BITS: &str = "80 0 0 80 0 0 cm BI /W 8 /H 8 /IM true /F /AHx ID 3C42A58199A5423C> EI";

/// How many objects the file of `document` holds.
fn objects_in(document: &Document) -> usize {
    let bytes = document.cos().bytes();
    bytes.windows(5).filter(|at| at == b" obj\n").count()
}

/// **A short procedure is written out wherever its glyph stands, and any other is a
/// form** that all its glyphs draw, with the resources of its font.
#[test]
fn a_procedure_is_written_out_or_a_form() {
    let bits = format!("{SHAPE} {BITS}");
    let long = format!("{SHAPE} {}", "10 10 50 50 re f ".repeat(300));
    let page = "BT /T3 20.3 Tf 9.1 9.7 Td (aabbcc) Tj 0 40 Td 80 Tz (abc) Tj ET";
    let fonts = type_3(&[&bits, &long, "100 0 d0 /Form Do"]);
    let input = document(&boxes(), &names(10), page, &fonts);
    let (after, outlined) = converts("a procedure", &input);
    assert_eq!(outlined, 6 + 3);
    let content = content(&after, 4);
    let made = ["BI", "Do", "f"].map(|operator| count(&content, operator));
    assert_eq!(made, [3, 6, 0], "{content}");
    // The catalog to the content, a form of each of the two, the resources they share,
    // and the four streams those name.
    assert_eq!(objects_in(&after), 4 + 2 + 1 + 4);
    // Where as many saves are open as may be the form says where it stands.
    for (saves, more) in [(27, [1, 1, 0]), (28, [0, 0, 1])] {
        let page = format!(
            "{} BT /T3 20.3 Tf 9.1 9.7 Td (a) Tj ET {}",
            "q ".repeat(saves),
            "Q ".repeat(saves)
        );
        let input = document(&boxes(), &names(10), &page, &fonts);
        let (after, _) = converts("deep", &input);
        let content = self::content(&after, 4);
        let made = ["q", "BI", "Do"].map(|operator| count(&content, operator));
        assert_eq!(made, [saves + more[0], more[1], more[2]], "{content}");
    }
}

/// **What stays text of a Type 3 font draws what it drew**: what its procedures draw is
/// converted for the glyphs that are, and stays as it is for those that are not.
#[test]
fn what_stays_of_a_type_3_font_draws_what_it_drew() {
    let mut fonts = type_3(&["100 0 d0 /Form Do"]);
    fonts[2] = form(FONT, "BT /F0 32 Tf 0 0 Td (A) Tj ET");
    let page = "/T3 50 Tf BT 100 100 Td (a) Tj ET 60 60 m 90 90 l BT 10 10 Td (a) Tj ET 90 60 l f";
    let input = document(&boxes(), &names(11), page, &fonts);
    let (after, report) = leaves("a path", &input, &[(3, WhyLeft::InPath)]);
    // The glyph, and that of the form its procedure draws.
    assert_eq!(report.outlined, 2);
    assert_eq!(text(&after).trim(), "A");
    // And so does one whose procedures cannot be drawn, for no matrix says where.
    let font = String::from_utf8(fonts[0].clone()).expect("ASCII");
    fonts[0] = font
        .replace("[.01 0 0 .01 0 0]", "[.01 0 0 .01]")
        .into_bytes();
    let page = "BT /T3 50 Tf 100 100 Td (a) Tj ET 0 0 90 90 re f";
    let input = document(&boxes(), &names(11), page, &fonts);
    let (_, report) = leaves("no matrix", &input, &[(3, WhyLeft::NoOutline)]);
    assert_eq!(report.outlined, 0);
}

/// **What a procedure leaves goes on after the glyph that stays**: a clip that waits for a
/// path to be painted (8.5.4), and none where one is ended in it; and one goes on from where
/// an outline before it would have left the current point.
#[test]
fn what_a_procedure_leaves_goes_on_after_it() {
    // One of no width is not to be put in a form, whose box would clip it all away, and so
    // stays; and what is shown with it does.
    let long = format!("100 0 d0 {}", "10 10 50 50 re f ".repeat(300));
    let page = |procedure: &str, content: &str| {
        let fonts = type_3(&[&long, procedure]);
        document(&boxes(), &names(11), content, &fonts)
    };
    let stays = "BT /T3 50 Tf 0 Tz 100 100 Td (ab) Tj 100 Tz ET";
    let text = "BT /F0 32 Tf 20 20 Td (A) Tj ET";
    let paths = "100 10 60 60 re f 60 100 60 60 re f";

    let clips = page(
        "100 0 d0 0 0 50 50 re W",
        &format!("{stays} {text} {paths}"),
    );
    let left = [(3, WhyLeft::NoOutline), (3, WhyLeft::InPath)];
    let (_, report) = leaves("a clip that waits", &clips, &left);
    assert_eq!(report.outlined, 0);

    let ends = page(
        "100 0 d0 9 9 9 9 re f",
        &format!("W {stays} {text} {paths}"),
    );
    let (_, report) = leaves("a clip that is ended", &ends, &[(3, WhyLeft::InPath)]);
    assert_eq!(report.outlined, 1);

    let begun = format!("20 90 m 60 90 l 60 120 l f {text} {stays} {paths}");
    let goes_on = page("100 0 d0 60 60 90 90 v 60 90 l f", &begun);
    let (_, report) = leaves("a path that goes on", &goes_on, &[(3, WhyLeft::Follows)]);
    assert_eq!((report.outlined, report.written), (0, Vec::new()));
}

/// **What draws itself through a glyph is drawn once** (8.10): the form the page shows
/// would be another without its text, and the procedure of the glyph that stays draws the
/// one it was.
#[test]
fn what_draws_itself_through_a_glyph_is_drawn_once() {
    let mut fonts = type_3(&["100 0 d0 0 0 60 60 re f 20 20 60 60 re f 99 0 0 99 0 0 cm /Form Do"]);
    let shown = "BT 9 9 Td ET /Half gs BT /T3 50 Tf 90 90 Td (a) Tj ET 0 0 60 60 re f";
    fonts[2] = form("", shown);
    let input = document(&boxes(), &names(10), "/Form Do", &fonts);
    let before = Document::open(input.clone()).expect("it opens");
    let (after, report) = leaves("a cycle", &input, &[(3, WhyLeft::DrawsItself)]);
    assert_eq!(report.written, []);
    assert_eq!(placed(&after), placed(&before));
}

/// **The glyphs of a Type 3 font are painted with their text object** (9.3.8): each as
/// one, so one that is painted twice is not to be told from it.
#[test]
fn a_text_object_of_procedures_is_painted_as_one() {
    let once = format!("{SHAPE} 0 0 100 100 re f");
    let twice = format!("{once} 20 20 40 40 re f");
    let see_through = "100 0 d0 /Half gs 0 0 1 rg 0 0 100 100 re f";
    let page = |state: &str, shown: &str| {
        let content =
            format!("1 0 0 rg 0 0 60 20 re f 0 .6 0 rg {state} BT /T3 40 Tf 10 10 Td {shown} ET");
        let fonts = type_3(&[&once, &twice, see_through]);
        document(&boxes(), &names(10), &content, &fonts)
    };
    for (state, shown, outlined) in [
        ("/Half gs", "(a) Tj 50 0 Td (a) Tj", 2),
        ("/Half gs /Each gs", "[(a) 50 (ab) 50 (c)] TJ", 4),
        ("", "[(a) 50 (b)] TJ", 2),
        ("", "[(a) -50 (c)] TJ", 2),
    ] {
        let (_, made) = converts(shown, &page(state, shown));
        assert_eq!(made, outlined, "{shown}");
    }
    for (state, shown) in [
        ("/Half gs", "[(a) 50 (a)] TJ"),
        ("/Half gs", "(b) Tj"),
        ("/Half gs", "(a) Tj /F0 32 Tf -8 0 Td (A) Tj"),
        ("", "[(a) 50 (c)] TJ"),
    ] {
        leaves(shown, &page(state, shown), &[(3, WhyLeft::Overlaps)]);
    }
}

/// Each character of the first page but its spaces, and where it stands, in
/// hundredths of a point.
fn placed(document: &Document) -> Vec<(String, i64, i64)> {
    let text = document.page(0).expect("a page").text();
    let lines = text.blocks().iter().flat_map(|block| &block.lines);
    let chars = lines
        .flat_map(|line| &line.chars)
        .filter(|char| char.text != " ");
    let in_hundredths = |v: f64| (v * 100.0).round() as i64;
    let each = chars.map(|char| {
        let (x, y) = char.origin;
        (char.text.clone(), in_hundredths(x), in_hundredths(y))
    });
    let mut each: Vec<_> = each.collect();
    each.sort();
    each
}

/// The content of `stream` as the document has it.
fn content(document: &Document, stream: u32) -> String {
    let editor = document.editor();
    let bytes = editor.stream_bytes(at(stream)).expect("it decodes");
    String::from_utf8(bytes).expect("ASCII")
}

/// How many operators of `content` are `operator`.
fn count(content: &str, operator: &str) -> usize {
    let mut operations = Operations::new(content.as_bytes());
    let mut count = 0;
    while let Some(operation) = operations.next_operation() {
        if operation.operator.is_empty() {
            break;
        }
        count += usize::from(operation.operator == operator.as_bytes());
    }
    count
}

/// **Text with no outline stays where it was**, by itself, and what the operators of
/// its text object set beside it stays in force: the leading of a `TD`, the spacing
/// of a `"`.
#[test]
fn text_without_an_outline_stays_where_it_was() {
    let shown = "BT /F0 25 Tf 10 150 Td (A) Tj (ACAC) Tj /F0 12.5 Tf 0 -20.5 TD (BA) Tj \
         1 2 (B B) \" (A) ' ET \
         BT /F0 25 Tf 60 100 Td [(C) -500 (C)] TJ (C) ' T* (B) Tj ET \
         BT /F0 25 Tf 100 60 Td (C) Tj ET 10 10 20 20 re f";
    let input = document(&type_1_font(), FONT, shown, &[]);
    let before = Document::open(input.clone()).expect("it opens");
    let (after, report) = converted_by("no outline", &input, &OutlineOptions::default());
    let left = TextLeft {
        within: at(3),
        why: WhyLeft::NoOutline,
    };
    assert_eq!(report.left, [left]);
    assert_eq!((report.outlined, report.dropped), (7, 0));
    let stays = placed(&before);
    let is_run = |(_, x, y): &(String, i64, i64)| *y == 15000 && *x > 1000;
    let stays: Vec<_> = stays
        .into_iter()
        .filter(|c| c.0 == "C" || is_run(c))
        .collect();
    assert_eq!(stays.len(), 4 + 3 + 1);
    assert_eq!(placed(&after), stays);
    let what = "no outline";
    same_picture(renders(&before).remove(0), renders(&after).remove(0), what);
    let content = content(&after, 4);
    assert_eq!(count(&content, "BT"), 1 + 2 + 1, "{content}");
    assert!(names_font(&after));
}

/// A Type 1 font of boxes on an em of 1024 units, each on whole pixels where the
/// font is 16 points large or a multiple of it, and 16 wide: `A`, `B` that is
/// narrower, `D` that goes round the other way, `E` with a hole in it, and a space.
/// It has no `C`.
fn boxes() -> Vec<Vec<u8>> {
    let across = |by| [n(&[by]), vec![HLINETO]].concat();
    let up = |by| [n(&[by]), vec![VLINETO]].concat();
    let to = |x, y| [n(&[x, y]), vec![RMOVETO]].concat();
    let begun = |parts: &[Vec<u8>]| [n(&[0, 1024]), vec![HSBW], parts.concat()].concat();
    let (closed, end) = (vec![CLOSEPATH], vec![ENDCHAR]);
    let whole = [across(1024), up(1024), across(-1024), closed.clone()].concat();
    let hole = [
        to(256, -768),
        up(512),
        across(512),
        up(-512),
        closed.clone(),
    ]
    .concat();
    let other = [to(0, 256), up(512), across(768), up(-512), closed].concat();
    let glyphs = [
        ("A", rect(1024, 0, 0, 1024, 1024)),
        ("B", rect(1024, 256, 0, 512, 1024)),
        ("D", begun(&[other, end.clone()])),
        ("E", begun(&[to(0, 0), whole, hole, end.clone()])),
        ("space", begun(&[end])),
    ];
    let codes = [(65, "A"), (66, "B"), (68, "D"), (69, "E"), (32, "space")];
    let mut program = type1_support::program(&glyphs, &[], &codes);
    let ([was, is], whole) = (
        ["[0.001 0 0 0.001", "[0.0009765625 0 0 0.0009765625"],
        &program,
    );
    let clear = whole.lengths[0];
    let stated = String::from_utf8(whole.bytes[..clear].to_vec()).expect("ASCII");
    let stated = stated.replace(was, is).into_bytes();
    program.lengths[0] = stated.len();
    program.bytes.splice(..clear, stated);
    simple_font(1000, "FontFile", type1_support::font_file(&program))
}

/// Two Type 3 fonts, `/T3` that brings the resources `own` and `/T4` that brings none,
/// whose glyphs for `A`, `B` and `D` are the procedures 15 to 17. Set at 16 points its
/// procedures are written in the space the text is, and at 32 twice as large.
fn drawn_letters(own: &str) -> [Vec<u8>; 2] {
    let font = |entries: &str| {
        let font = format!(
            "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 16 16] /FontMatrix [.0625 0 0 .0625 0 0] \
             /CharProcs << /A 15 0 R /B 16 0 R /D 17 0 R >> /Encoding << /Differences [65 /A /B \
             68 /D] >> /FirstChar 65 /LastChar 69 /Widths [16 20 16 24 16] {entries} >>"
        );
        font.into_bytes()
    };
    [font(own), font("")]
}

/// An operator of a page of [`boxes`], everything it draws on whole pixels, at half
/// the width too.
fn operator() -> impl Strategy<Value = String> {
    let one_of = |all: &'static [&'static str]| proptest::sample::select(all);
    let at = || (0..100i32, 0..100i32);
    let shows = "[ABDE ]{1,3}";
    prop_oneof![
        8 => one_of(&["BT", "BT", "ET", "/F0 16 Tf", "BT /F0 16 Tf"]).prop_map(String::from),
        2 => one_of(&["/F1 16 Tf", "/F0 32 Tf", "/Nope 16 Tf", "/F0 -16 Tf", "/Font gs"])
            .prop_map(String::from),
        4 => one_of(&["/T3 16 Tf", "/T3 16 Tf", "/T3 32 Tf", "/T4 16 Tf"]).prop_map(String::from),
        3 => one_of(&["0 Tr", "1 Tr", "2 Tr", "3 Tr"]).prop_map(String::from),
        2 => one_of(&["4 Tr", "5 Tr", "6 Tr", "7 Tr", "7 Tr"]).prop_map(String::from),
        2 => one_of(&["2 Tc", "4 Tw", "50 Tz", "100 Tz", "20 TL", "4 Ts", "0 Ts", "T*"])
            .prop_map(String::from),
        6 => at().prop_map(|(x, y)| format!("{x} {y} Td")),
        2 => at().prop_map(|(x, y)| format!("{x} -{y} TD")),
        3 => at().prop_map(|(x, y)| format!("1 0 0 1 {x} {y} Tm")),
        2 => at().prop_map(|(x, y)| format!("0 1 -1 0 {x} {y} Tm")),
        12 => shows.prop_map(|text| format!("({text}) Tj")),
        3 => (shows, -9..9i32, shows).prop_map(|(a, by, b)| format!("[({a}) {} ({b})] TJ", by * 125)),
        2 => shows.prop_map(|text| format!("({text}) '")),
        2 => shows.prop_map(|text| format!("2 4 ({text}) \"")),
        1 => one_of(&["(ACA) Tj", "(C) '", "() Tj", "Tj", "1 (A) (B) \"", "125 TJ"])
            .prop_map(String::from),
        4 => one_of(&["q", "q", "Q", "Q", "/Span BMC", "EMC"]).prop_map(String::from),
        3 => one_of(&["1 0 0 rg", "0 0 1 rg", "0 .5 0 RG", "2 w", "4 w", "/Pattern cs /Cell scn"])
            .prop_map(String::from),
        4 => one_of(&["/Half gs", "/Half gs", "/Whole gs", "/Mul gs", "/Each gs", "/Mask gs", "/Both gs"])
            .prop_map(String::from),
        3 => at().prop_map(|(x, y)| format!("{x} {y} 20 30 re f")),
        1 => at().prop_map(|(x, y)| format!("{x} {y} 40 30 re W n")),
        1 => at().prop_map(|(x, y)| format!("{x} {y} m")),
        1 => at().prop_map(|(x, y)| format!("{x} {y} l")),
        2 => one_of(&["h", "S", "n", "f", "W", "9 9 re", "50 60 70 80 v"]).prop_map(String::from),
        4 => one_of(&["/X Do", "/Y Do", "/Z Do"]).prop_map(String::from),
        2 => (at(), 0..4usize).prop_map(|((x, y), way)| {
            let way = ["1 0 0 1", "0 1 -1 0", "-1 0 0 1", "2 0 0 2"][way];
            format!("{way} {x} {y} cm")
        }),
    ]
}

/// A document whose page is the first of `streams` and draws the rest: two forms, of
/// which the second brings resources, a mask's group and a tiling pattern's cell; and
/// two Type 3 fonts whose glyphs `A` and `B` are `procedures`.
fn everything(streams: &[String], procedures: &[String]) -> Vec<u8> {
    let names = "/Font << /F0 5 0 R /F1 8 0 R /T3 13 0 R /T4 14 0 R >> \
        /XObject << /X 9 0 R /Y 10 0 R >> \
        /Pattern << /Cell 12 0 R >> /ExtGState << /Half << /ca .5 /CA .5 >> \
        /Whole << /ca 1 /CA 1 /BM /Normal /SMask /None /TK true >> /Each << /TK false >> \
        /Mul << /BM /Multiply >> /Font << /Font [5 0 R 16] >> \
        /Mask << /SMask << /S /Luminosity /G 11 0 R >> >> \
        /Both << /TK false /SMask << /S /Luminosity /G 11 0 R >> >> >>";
    let page = format!("2 w {}", streams[0]);
    let own = format!("/Resources << {names} >>");
    let drawn = drawn_letters(&own);
    let group = "/Group << /S /Transparency /CS /DeviceGray >>";
    let more = [
        font_of_width(500),
        form("", &streams[1]),
        form(&own, &streams[2]),
        form(group, &format!("1 g 0 0 200 200 re f {}", streams[3])),
        form(
            &format!("/PatternType 1 /PaintType 1 /TilingType 1 /XStep 50 /YStep 50 {own}"),
            &format!("0 1 1 rg 0 0 50 25 re f {}", streams[4]),
        ),
        drawn[0].clone(),
        drawn[1].clone(),
        raw_stream("", procedures[0].as_bytes()),
        raw_stream("", procedures[1].as_bytes()),
        raw_stream("", b"16 0 0 0 16 16 d1 0 0 16 16 re f"),
    ];
    document(&boxes(), &own, &page, &more)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Whatever a page and what it draws hold, converted they draw what they drew;
    /// what is left of the text stands where it stood; and where nothing is said to
    /// be left nothing is.
    #[test]
    fn any_page_draws_what_it_drew(streams in proptest::collection::vec((
        proptest::sample::select(&["", "/F0 16 Tf BT 40 40 Td", "/Half gs /F0 16 Tf BT"][..]),
        proptest::collection::vec(operator(), 0..16),
    ), 5), procedures in proptest::collection::vec((
        proptest::sample::select(&["16 0 d0", "16 0 0 0 99 99 d1", "16 0 0 0 99 99 d1 BT", ""][..]),
        proptest::collection::vec(operator(), 0..8),
    ), 2)) {
        let whole = |(first, rest): &(&str, Vec<String>)| format!("{first} {}", rest.join("\n"));
        let streams: Vec<String> = streams.iter().map(whole).collect();
        let procedures: Vec<String> = procedures.iter().map(whole).collect();
        let input = everything(&streams, &procedures);
        let before = Document::open(input.clone()).expect("it opens");
        let mut editor = before.editor();
        let report = outline_text::apply(&mut editor, &OutlineOptions::default());
        let report = report.expect("it converts");
        let after = Document::open(editor.save(&WriteOptions::default())).expect("it opens");
        let is_alike = renders(&before)[0].data == renders(&after)[0].data;
        prop_assert!(is_alike, "{}", content(&after, 4));
        let (stood, stands) = (placed(&before), placed(&after));
        prop_assert!(stands.iter().all(|char| stood.contains(char)), "{stood:?} {stands:?}");
        prop_assert!(!report.left.is_empty() || stands.is_empty(), "{stands:?}");
    }
}

/// The conversion of `input` leaves of its text what `left` says, and draws the same.
#[track_caller]
fn leaves(what: &str, input: &[u8], left: &[(u32, WhyLeft)]) -> (Document, OutlineReport) {
    let before = Document::open(input.to_vec()).expect("it opens");
    let (after, report) = converted_by(what, input, &OutlineOptions::default());
    let is = |(num, why): &(u32, WhyLeft)| TextLeft {
        within: at(*num),
        why: *why,
    };
    let left: Vec<TextLeft> = left.iter().map(is).collect();
    assert_eq!(report.left, left, "{what}");
    for (before, after) in renders(&before).into_iter().zip(renders(&after)) {
        assert!(ink(&before) > 100, "{what} draws something");
        same_picture(before, after, what);
    }
    (after, report)
}

/// A stream of more operators in text objects than are told apart stays as it is, and is
/// named: what is held of one of them is many times as long as it is (ruling 1).
#[test]
fn a_stream_of_more_text_operators_than_are_held_stays() {
    use tinker_pdf_content::filter::MAX_PLACES;

    let lines = "T* ".repeat(MAX_PLACES / 4);
    let content = format!("BT /F0 32 Tf 10 100 Td (AB) Tj {lines}ET");
    let input = document(&curvy_font_objects(), FONT, &content, &[]);
    let (_, report) = leaves("a page of lines", &input, &[(3, WhyLeft::TooLarge)]);
    assert_eq!((report.outlined, report.written), (0, Vec::new()));
}

/// **A form is converted as each thing that draws it has it drawn.** It takes the
/// font, the size and the rendering mode of what draws it (8.10.1), at any remove:
/// its object holds the first thing it comes to, each other is a copy, and two
/// drawings that come to the same share one.
#[test]
fn a_form_is_converted_in_each_state_it_is_drawn_in() {
    let names = "/Resources << /Font << /F0 5 0 R /F1 8 0 R >> \
        /XObject << /X 9 0 R /Y 10 0 R >> >>";
    let page = "/F0 16 Tf /X Do q 1 0 0 1 0 40 cm /F1 16 Tf /X Do Q q 1 0 0 1 90 0 cm /X Do \
         1 0 0 1 0 40 cm /F0 32 Tf /Y Do 1 0 0 1 0 60 cm 1 Tr 4 w /Y Do Q";
    let more = [
        font_of_width(500),
        form("", "BT 5 5 Td (AB) Tj ET"),
        form("", "/X Do"),
    ];
    let (after, outlined) = converts("forms", &document(&boxes(), names, page, &more));
    // Four ways to draw the one, two of them by two ways to draw the other.
    assert_eq!(outlined, 4 * 2);
    let content = content(&after, 4);
    assert_eq!(count(&content, "Do"), 5, "{content}");
    let objects = after
        .cos()
        .bytes()
        .windows(5)
        .filter(|at| at == b" obj\n")
        .count();
    assert_eq!(
        objects,
        4 + 4 + 2,
        "the catalog to the content, and the forms"
    );
}

/// **A form that draws itself is drawn once** (8.10), in each state it is drawn in: a
/// copy of it asks for no other drawing of the form it is a copy of.
#[test]
fn a_form_that_draws_itself_is_drawn_once() {
    let names = "/Resources << /Font << /F0 5 0 R >> /XObject << /X 8 0 R >> >>";
    let page = "/F0 16 Tf /X Do q 1 0 0 1 60 0 cm /F0 32 Tf /X Do Q";
    let more = [form("", "BT 5 5 Td (A) Tj ET 1 0 0 1 0 40 cm /X Do")];
    let (after, outlined) = converts("itself", &document(&boxes(), names, page, &more));
    assert_eq!(outlined, 2);
    let objects = after
        .cos()
        .bytes()
        .windows(5)
        .filter(|at| at == b" obj\n")
        .count();
    assert_eq!(objects, 4 + 2, "the catalog to the content, and the forms");
}

/// **What a page draws is converted wherever it stands**: a form drawn by a form, the
/// group of a soft mask, the cell of a tiling pattern, each state and look of an
/// annotation, and a form that is named and drawn nowhere.
#[test]
fn everything_a_page_draws_is_converted() {
    let names = "/Resources << /Font << /F0 5 0 R >> /XObject << /X 8 0 R /Unused 9 0 R >> \
        /Pattern << /Cell 10 0 R >> /ExtGState << /Mask << /SMask << /S /Luminosity \
        /G 11 0 R >> >> /Sized << /Font [5 0 R 16] >> >> >> /Annots [<< /Type /Annot \
        /Subtype /Stamp /Rect [150 150 190 190] /AS /On /AP << /N << /On 12 0 R \
        /Off 13 0 R >> /D 14 0 R >> >>]";
    let page = "/Sized gs BT 5 5 Td (A) Tj ET /X Do /Pattern cs /Cell scn 100 0 90 90 re f \
        q /Mask gs 0 0 1 rg 0 100 90 90 re f Q";
    let text = |size: u32, shown: &str| format!("BT /F0 {size} Tf 4 4 Td ({shown}) Tj ET");
    let looks = "/Subtype /Form /BBox [0 0 40 40]";
    let look = |shown| raw_stream(&format!("{looks} {FONT}"), text(32, shown).as_bytes());
    let cell = "/PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 20 20] /XStep 20 /YStep 20";
    let group = format!("{FONT} /Group << /S /Transparency /CS /DeviceGray >>");
    let more = [
        form("", "q 1 0 0 1 40 0 cm /Unused gs BT 5 5 Td (B) Tj ET Q"),
        form(FONT, &text(16, "A")),
        raw_stream(&format!("{cell} {FONT}"), text(16, "D").as_bytes()),
        form(
            &group,
            &format!(
                "1 g 0 0 200 200 re f 0 g 1 0 0 1 0 100 cm {}",
                text(32, "AB")
            ),
        ),
        look("A"),
        look("B"),
        look("D"),
    ];
    let (after, outlined) = converts("everything", &document(&boxes(), names, page, &more));
    assert_eq!(outlined, 1 + 1 + 1 + 1 + 2 + 3);
    // Nothing names the font any more, not the state that set it either.
    assert!(!names_font(&after));
}

/// And an appearance that brings no resources, whose text is in the font that its page has
/// by that name (12.5.5, 7.8.3): one on two pages, each of which has another.
#[test]
fn an_appearance_is_converted_in_the_fonts_of_its_page() {
    let page = |font: u32| {
        let shown = "<< /Type /Annot /Subtype /Stamp /Rect [0 0 200 200] /AP << /N 9 0 R >> >>";
        format!("{PAGE} /Resources << /Font << /F0 {font} 0 R >> >> /Annots [{shown}]")
    };
    let more = [
        font_of_width(500),
        form("", "BT /F0 32 Tf 4 4 Td (ABD) Tj ET"),
    ];
    let input = pages(&[&page(5), &page(8)], &boxes(), "", &more);
    let (after, outlined) = converts("an appearance on two pages", &input);
    assert_eq!(outlined, 6);
    assert!(!names_font(&after));

    // Where one page alone is converted, the other shows its text still.
    let before = Document::open(input.clone()).expect("it opens");
    let mut editor = before.editor();
    let report = outline_text::page(&mut editor, 0, &OutlineOptions::default());
    assert_eq!(report.expect("it converts").outlined, 3);
    let saved = editor.save(&WriteOptions::default());
    let handed = written_support::Handed::from(saved).with_copies(editor.copies());
    let after = rewritten("an appearance on one of them", input, handed);
    let text = |index| {
        let page = after.page(index).expect("a page");
        page.annotation_text(0).expect("it draws").plain_text()
    };
    assert_eq!((text(0).trim(), text(1).trim()), ("", "ABD"));
    for (before, after) in renders(&before).into_iter().zip(renders(&after)) {
        same_picture(before, after, "an appearance on one of them");
    }
}

/// **A text object is painted as one** (9.3.8): glyphs that let through what is under
/// them do not show one another where they overlap. Apart they are paths of their
/// own, and overlapping they are one path, where they go round alike; the rest stays.
#[test]
fn a_text_object_is_painted_as_one() {
    let names = "/Resources << /Font << /F0 5 0 R >> /ExtGState << /Half << /ca .5 /CA .5 >> \
        /Each << /TK false >> /Both << /TK false /SMask << /S /Luminosity /G 8 0 R >> >> >> >>";
    let group = "/Group << /S /Transparency /CS /DeviceGray >>";
    let mask = "1 g 0 0 200 200 re f 0 g BT /F0 16 Tf 9 9 Td (B) Tj ET";
    let more = [form(&format!("{FONT} {group}"), mask)];
    let page = |object: &str| {
        let each = if object.starts_with("/Each") {
            "/Each gs"
        } else {
            ""
        };
        let shown = object.trim_start_matches("/Each ");
        format!(
            "1 0 0 rg 0 0 60 20 re f 0 0 1 rg /Half gs {each} 2 w \
             BT /F0 32 Tf 5 5 Td {shown} ET"
        )
    };
    let page = |object: &str| document(&boxes(), names, &page(object), &more);
    let paths = |object: &str, outlined: usize| {
        let (after, made) = converts(object, &page(object));
        // The glyph of the mask is one more.
        assert_eq!(made, outlined + 1, "{object}");
        let content = content(&after, 4);
        ["f", "S", "B"].map(|operator| count(&content, operator))
    };
    // The rectangle of the page is one more.
    assert_eq!(paths("(AB) Tj (E) Tj", 3), [1 + 3, 0, 0]);
    assert_eq!(paths("[(A) 500 (B) 500 (E)] TJ", 3), [1 + 1, 0, 0]);
    assert_eq!(paths("1 Tr [(A) 500 (D)] TJ", 2), [1, 1, 0]);
    assert_eq!(paths("/Each [(A) 500 (D)] TJ", 2), [1 + 2, 0, 0]);
    assert_eq!(paths("2 Tr [(A) -1000 (B)] TJ", 2), [1, 0, 2]);
    for object in [
        // One that goes round the other way would cut the first out.
        "[(A) 500 (D)] TJ",
        // Of two colours neither is one path with the other.
        "[(A) 500] TJ 0 1 0 rg (A) Tj",
        // A stroke stands on its own fill as on that of another glyph.
        "2 Tr [(A) 500 (A)] TJ",
        // A rectangle is no part of a text object, and is painted with it as one.
        "(A) Tj 10 10 50 20 re f",
    ] {
        leaves(object, &page(object), &[(3, WhyLeft::Overlaps)]);
    }
    // That another way is set inside a text object does nothing to the text after it,
    // whichever of the two goes, and whatever is set with it.
    for state in ["/Each", "/Both"] {
        for object in [
            format!("(B) Tj {state} gs ET BT /F0 32 Tf 25 5 Td (A) Tj 10 10 50 20 re f"),
            format!("(A) Tj {state} gs 10 10 50 20 re f ET BT /F0 32 Tf 45 25 Td (B) Tj"),
        ] {
            let (_, report) = leaves(&object, &page(&object), &[(3, WhyLeft::Overlaps)]);
            assert_eq!(report.outlined, 1 + 1, "{object}");
        }
    }
}

/// **What something after it goes on from stays**: text shown while a path is under
/// construction, text before one that is begun from the current point, and text
/// before what is shown with no text object open and has no outline.
#[test]
fn text_that_something_goes_on_from_stays() {
    let shown = "BT /F0 32 Tf 20 20 Td (A) Tj ET";
    let page = |content: &str| document(&boxes(), FONT, content, &[]);
    let inside = format!("{shown} 60 60 m 90 90 l BT /F0 16 Tf (B) Tj ET 90 60 l f");
    let (_, report) = leaves("a path", &page(&inside), &[(3, WhyLeft::InPath)]);
    assert_eq!(report.outlined, 1);
    for after in ["60 60 90 90 v 60 90 l f", "h 60 90 l 90 90 l f", "(C) Tj"] {
        let content = format!("20 90 m 60 90 l 60 120 l f {shown} {after}");
        let (_, report) = leaves(after, &page(&content), &[(3, WhyLeft::Follows)]);
        assert_eq!((report.outlined, report.written), (0, Vec::new()));
    }
    // One that sets its own point does not.
    converts(
        "a path of its own",
        &page(&format!("{shown} 60 60 m h 60 60 90 90 v 60 90 l f")),
    );
}

/// **One page is converted by itself**: what another draws too, of its content and of
/// what that draws, is copied for it, and the other draws and reads what it did.
#[test]
fn a_page_is_converted_by_itself() {
    let names = "/Resources << /Font << /F0 5 0 R >> /XObject << /X 8 0 R >> >>";
    let page = format!("{PAGE} {names}");
    let content = "BT /F0 32 Tf 20 20 Td (A) Tj ET /X Do";
    let more = [form("", "BT 60 60 Td (B) Tj ET")];
    let input = pages(&[&page, &page], &boxes(), content, &more);
    let before = Document::open(input.clone()).expect("it opens");
    let mut editor = before.editor();
    let report = outline_text::page(&mut editor, 1, &OutlineOptions::default());
    let report = report.expect("it converts");
    assert_eq!((report.outlined, report.left.len()), (2, 0));
    let saved = editor.save(&WriteOptions::default());
    let handed = written_support::Handed::from(saved).with_copies(editor.copies());
    let after = rewritten("one page", input, handed);
    let text = |index| after.page(index).expect("a page").text().plain_text();
    assert_eq!((text(0).contains('A'), text(0).contains('B')), (true, true));
    assert_eq!(text(1), "");
    for (before, after) in renders(&before).into_iter().zip(renders(&after)) {
        same_picture(before, after, "one page");
    }
    let past = outline_text::page(&mut editor, 2, &OutlineOptions::default());
    let none = tinker_pdf::content_filter::FilterError::NoSuchPage { page: 2, pages: 2 };
    assert_eq!(past, Err(none));
}

/// **What pages share is converted once where it comes to the same**, and where it
/// does not a page has its own.
#[test]
fn pages_share_what_comes_to_the_same() {
    let content = "BT /F0 32 Tf 20 20 Td (AB) Tj ET";
    let own = format!("{PAGE} {FONT}");
    let other = format!("{PAGE} /Resources << /Font << /F0 8 0 R >> >>");
    let input = |all: &[&str]| pages(all, &boxes(), content, &[font_of_width(500)]);
    let (after, outlined) = converts("shared", &input(&[&own, &own]));
    assert_eq!(outlined, 2 * 2, "both pages are read");
    let streams = |after: &Document| {
        let bytes = after.cos().bytes().to_vec();
        bytes.windows(9).filter(|at| at == b"endstream").count()
    };
    assert_eq!(streams(&after), 1);
    let (after, _) = converts("apart", &input(&[&own, &other, &own]));
    assert_eq!(streams(&after), 2);
}

/// **Invisible text is gone** and what marks it stays, with what it says: the
/// structured reading of a page still has the text a property list states.
#[test]
fn invisible_text_is_dropped() {
    let content = "/Span << /MCID 0 /ActualText (seen) >> BDC BT /F0 16 Tf 3 Tr 5 5 Td (AB) Tj \
        (C) Tj ET EMC BT 0 Tr 40 40 Td (A) Tj ET";
    let input = document(&boxes(), FONT, content, &[]);
    let (after, report) = leaves("invisible", &input, &[]);
    assert_eq!((report.outlined, report.dropped), (1, 3));
    let content = self::content(&after, 4);
    assert_eq!(
        (count(&content, "BDC"), count(&content, "EMC")),
        (1, 1),
        "{content}"
    );
    assert_eq!((text(&after), names_font(&after)), (String::new(), false));
}

/// **What is not read is said not to be**: a page is converted beside a part of its
/// content that does not decode, and keeps the fonts that may ask for.
#[test]
fn a_page_that_does_not_decode_is_said_to() {
    let page = format!("{} {FONT}", PAGE.replace("4 0 R", "[4 0 R 8 0 R]"));
    let shown = "BT /F0 32 Tf 20 20 Td (A) Tj ET";
    let more = [b"<< /No /Stream >>".to_vec()];
    let input = pages(&[&page], &boxes(), shown, &more);
    let (after, report) = leaves("unread", &input, &[(3, WhyLeft::Unread)]);
    assert_eq!((report.outlined, text(&after).as_str()), (1, ""));
    assert!(names_font(&after));
}

/// **Text in a font that is not embedded is drawn in the face that stands in for it**,
/// and needs none any more.
#[test]
fn text_is_drawn_in_the_face_that_stands_in_for_its_font() {
    let font = [b"<< /Type /Font /Subtype /TrueType /BaseFont /Unheard >>".to_vec()];
    let input = document(&font, FONT, &in_every_mode("!\"#$"), &[]);
    let face: Arc<dyn FontProvider> = Arc::new(SimpleFontProvider::new(curvy_font()));
    let with_face = OpenOptions::default().with_fonts(Arc::clone(&face));
    let before = Document::open_with(input.clone(), &with_face).expect("it opens");
    let options = OutlineOptions {
        fonts: Some(face),
        ..OutlineOptions::default()
    };
    let (after, report) = converted_by("a face", &input, &options);
    assert_eq!((report.outlined, report.left.len()), (3 * 4 * 4, 0));
    assert_eq!((text(&after), names_font(&after)), (String::new(), false));
    let (before, after) = (renders(&before).remove(0), renders(&after).remove(0));
    assert!(ink(&before) > 100);
    same_picture(before, after, "a face");
}

/// **A form keeps the fonts its fields are filled in with**, which a viewer that makes
/// their appearances anew asks for (12.7.4.3).
#[test]
fn a_form_keeps_the_fonts_of_its_fields() {
    let page = format!("{PAGE} /Annots [8 0 R]");
    let field = "<< /Type /Annot /Subtype /Widget /FT /Tx /T (name) /V (A) /P 3 0 R \
        /Rect [20 20 60 60] /DA (/F0 32 Tf 0 g) /AP << /N 9 0 R >> >>";
    let look = form(FONT, "/Tx BMC q BT /F0 32 Tf 0 g 0 0 Td (A) Tj ET Q EMC");
    let look = String::from_utf8(look)
        .expect("ASCII")
        .replace("200 200", "40 40");
    let more = [field.as_bytes().to_vec(), look.into_bytes()];
    let mut objects = objects(&[&page], &boxes(), "", &more);
    let named = "/AcroForm << /Fields [8 0 R] /DR << /Font << /F0 5 0 R >> >> >>";
    objects[0] = format!("<< /Type /Catalog /Pages 2 0 R {named} >>").into_bytes();
    let (after, outlined) = converts("a field", &raw_pdf(&objects));
    assert_eq!(outlined, 1);
    let bytes = after.cos().bytes();
    let named = bytes.windows(9).filter(|here| here == b"/F0 5 0 R").count();
    assert_eq!(named, 1, "by the form, and not by the appearance");
}
