//! MathML laid out (`docs/design/mathml.md`): each element's box and each
//! child's place against MathML Core's arithmetic over the committed
//! mathematics face's own numbers.
//!
//! Every expected figure is computed here, from the `MATH` table, the `glyf`
//! boxes and the advances `mathml_support::face` decodes from the file, by the
//! rule of the specification each test names. No figure is read off the engine
//! (ruling 13).
//!
//! An element's box is asked of the page: each is given a background, whose
//! rectangle is its border box, and a run's baseline is its own.

mod mathml_support;

use std::collections::BTreeMap;

use mathml_support::face::{data_url, Glyph, MathFace};
use tinker_pdf::epub::ocf::Encryption;
use tinker_pdf::epub::paint::BookMetrics;
use tinker_pdf::epub::read::{read_dom, Context, Resources, Unavailable, UA_STYLESHEET};
use tinker_pdf::epub::{typeface, xhtml, Limits};
use tinker_pdf::Document;
use tinker_pdf_css::cascade::ComputedStyle;
use tinker_pdf_css::media::MediaContext;
use tinker_pdf_css::parser::parse as css_parse;
use tinker_pdf_css::property::MathScale;
use tinker_pdf_css::{Budget as CssBudget, NoImports};
use tinker_pdf_layout::{layout, Options, Page, TextRun};

/// The size every formula here is set at, in CSS pixels, and with a thousand
/// units to an em the pixels of a unit.
const SIZE: f64 = 40.0;
const UNIT: f64 = SIZE / 1000.0;

/// The face, served to the document under one name.
struct Served<'f>(&'f MathFace);

impl Resources for Served<'_> {
    fn fetch(
        &mut self,
        _: &str,
        reference: &str,
        _: &Limits,
    ) -> Result<(String, Vec<u8>), Unavailable> {
        match reference {
            "math.ttf" => Ok((reference.to_owned(), self.0.sfnt.clone())),
            _ => Err(Unavailable::Missing),
        }
    }
}

/// A box: its left edge, and its top and bottom from the baseline of the
/// formula, heights upwards; and its width.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Box {
    x: f64,
    width: f64,
    ascent: f64,
    descent: f64,
}

/// One formula laid out at the left of a page, its own baseline and left edge
/// at nought.
struct Laid {
    page: Page,
    /// Where the formula's left edge and baseline are on the page.
    origin: (f64, f64),
    ids: BTreeMap<String, u32>,
}

impl Laid {
    /// The border box of the element `id`.
    #[track_caller]
    fn at(&self, id: &str) -> Box {
        let anchor = self.ids.get(id).unwrap_or_else(|| panic!("no #{id}"));
        let fragment = self
            .page
            .boxes
            .iter()
            .find(|fragment| fragment.anchor == Some(*anchor))
            .unwrap_or_else(|| panic!("#{id} paints no box"));
        Box {
            x: fragment.x - self.origin.0,
            width: fragment.width,
            ascent: self.origin.1 - fragment.y,
            descent: fragment.y + fragment.height - self.origin.1,
        }
    }

    /// The runs of the element `id`: each one's text, its left edge and how
    /// far its baseline is above the formula's.
    #[track_caller]
    fn runs(&self, id: &str) -> Vec<(&str, f64, f64)> {
        let anchor = self.ids.get(id).unwrap_or_else(|| panic!("no #{id}"));
        self.page
            .runs
            .iter()
            .filter(|run| run.anchor == Some(*anchor))
            .map(|run: &TextRun| {
                (
                    run.text.as_str(),
                    run.x - self.origin.0,
                    self.origin.1 - run.y,
                )
            })
            .collect()
    }
}

/// `formula`, the inside of a `<math>`, laid out in the face at [`SIZE`]
/// pixels. `attributes` are the `<math>`'s own.
#[track_caller]
fn formula(face: &MathFace, attributes: &str, formula: &str) -> Laid {
    // A strut of no width whose foot is the formula's baseline and left edge.
    let markup = format!(
        "<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>t</title><style>\
         @font-face {{ font-family: Face; src: url(math.ttf) }}\
         body {{ margin: 0; font-size: {SIZE}px; line-height: 1 }}\
         math {{ font-family: Face }}\
         math * {{ background-color: silver }}\
         </style></head><body><div>\
         <math xmlns=\"http://www.w3.org/1998/Math/MathML\" {attributes}>\
         <mpadded id=\"origin\" width=\"0px\" height=\"1px\" depth=\"0px\"></mpadded>\
         <mrow id=\"all\">{formula}</mrow></math></div></body></html>"
    );
    let dom = xhtml::read(markup.as_bytes(), &tinker_pdf_xml::Limits::DEFAULT).expect("markup");
    let limits = Limits::DEFAULT;
    let media = MediaContext::screen(2000.0, 2000.0);
    let mut budget = CssBudget::new(&limits.css);
    let ua = css_parse(
        UA_STYLESHEET.as_bytes(),
        None,
        &NoImports,
        &media,
        &limits.css,
        &mut budget,
    )
    .expect("the committed sheet");
    // The two percentages `font-size: math` is computed from.
    let mut initial = ComputedStyle::initial();
    initial.math_scale = MathScale {
        script: face.constant("scriptPercentScaleDown") / 100.0,
        script_script: face.constant("scriptScriptPercentScaleDown") / 100.0,
    };
    let context = Context {
        ua: &[ua],
        author: &[],
        limits: &limits,
        css_limits: &limits.css,
        media: &media,
        pre_paginated: false,
        initial: &initial,
    };
    let mut served = Served(face);
    let reading = read_dom(&mut served, "t.xhtml", dom, &context, &mut budget).expect("a cascade");
    let faces = typeface::load(
        &mut served,
        &reading.font_faces,
        None,
        &Encryption::default(),
        &limits,
    );
    assert_eq!(faces.faces().len(), 1, "{:?}", faces.defects());
    let laid = layout(
        &reading.tree,
        &BookMetrics::with(&faces),
        &Options::new(2000.0, 2000.0),
        &limits.layout,
    )
    .expect("a layout");
    assert_eq!(laid.pages.len(), 1);
    let ids: BTreeMap<String, u32> = reading
        .dom
        .nodes
        .iter()
        .enumerate()
        .filter_map(|(at, node)| Some((node.id.clone()?, at as u32)))
        .collect();
    let mut out = Laid {
        page: laid.pages.into_iter().next().expect("a page"),
        origin: (0.0, 0.0),
        ids,
    };
    let origin = out.at("origin");
    out.origin = (origin.x, origin.descent);
    out
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

#[track_caller]
fn assert_box(found: Box, expected: Box, what: &str) {
    let same = near(found.x, expected.x)
        && near(found.width, expected.width)
        && near(found.ascent, expected.ascent)
        && near(found.descent, expected.descent);
    assert!(same, "{what}: found {found:?}, expected {expected:?}");
}

/// A token's box from its glyphs: their advances together, and the highest and
/// lowest of their ink (3.2.1.1).
fn token(glyphs: &[Glyph], x: f64, unit: f64) -> Box {
    let most = |of: fn(&Glyph) -> f64| glyphs.iter().map(of).fold(f64::NEG_INFINITY, f64::max);
    Box {
        x,
        width: glyphs.iter().map(|glyph| glyph.advance).sum::<f64>() * unit,
        ascent: most(|glyph| glyph.top) * unit,
        descent: most(|glyph| -glyph.bottom) * unit,
    }
}

/// 3.2 and 3.3.1 to 3.3.7: the tokens, `mspace`, `mpadded` and the elements
/// that are rows, each box computed from the face.
#[test]
fn tokens_rows_and_spaces_have_the_metrics_of_the_face() {
    let face = MathFace::committed();
    // One letter is its mathematical italic, which leans by its correction;
    // letters together, digits and an `ms` are as they are written.
    let shown = formula(
        &face,
        "",
        "<mi id=\"f\">f</mi><mi id=\"sin\">sin</mi><mn id=\"n\">12</mn>\
         <mi id=\"up\" mathvariant=\"normal\">f</mi><ms id=\"s\" lquote=\"[\" rquote=\"]\">g</ms>\
         <mi id=\"b\" mathvariant=\"bold\">f</mi>",
    );
    let letters = |text: &str| -> Vec<Glyph> { text.chars().map(|c| face.glyph(c)).collect() };
    let lean = face.glyph('\u{1D453}').italic;
    assert!(lean > 0.0, "the face leans its italic f");
    let mut x = 0.0;
    let mut tallest = (f64::NEG_INFINITY, f64::NEG_INFINITY);
    // What the letter before leans past its advance, which an upright one
    // clears (3.3.1.2).
    let mut leaning = 0.0;
    for (id, text) in [
        ("f", "\u{1D453}"),
        ("sin", "sin"),
        ("n", "12"),
        ("up", "f"),
        ("s", "[g]"),
        ("b", "\u{1D41F}"),
    ] {
        let glyphs = letters(text);
        let own = match glyphs.as_slice() {
            [only] => only.italic * UNIT,
            _ => 0.0,
        };
        if own == 0.0 {
            x += leaning;
        }
        let expected = token(&glyphs, x, UNIT);
        assert_box(shown.at(id), expected, id);
        assert_eq!(shown.runs(id), [(text, shown.at(id).x, 0.0)], "{id}");
        x += expected.width;
        leaning = own;
        tallest.0 = tallest.0.max(expected.ascent);
        tallest.1 = tallest.1.max(expected.descent);
    }
    let row = Box {
        x: 0.0,
        width: x + leaning,
        ascent: tallest.0,
        descent: tallest.1,
    };
    assert_box(shown.at("all"), row, "the row");

    // Text a line could be broken in is a line of text: the face's own height
    // with the leading `line-height: normal` leaves either side, a fifth of an
    // em more than the em in all.
    let shown = formula(
        &face,
        "",
        "<mtext id=\"t\">if x</mtext><mtext id=\"u\">so</mtext>",
    );
    let (ascent, descent) = face.line();
    let leading = (1200.0 - (ascent + descent)) / 2.0;
    let words = token(&letters("if x"), 0.0, UNIT);
    let line = Box {
        ascent: (ascent + leading) * UNIT,
        descent: (descent + leading) * UNIT,
        ..words
    };
    assert_box(shown.at("t"), line, "a token of two words");
    assert_box(
        shown.at("u"),
        token(&letters("so"), words.width, UNIT),
        "a token of one",
    );

    // Operators, by the dictionary (3.2.4.2): four eighteenths of an em either
    // side of a plus, none before a comma and three after it, none about a
    // sign, and what an attribute states.
    let em = SIZE / 18.0;
    let shown = formula(
        &face,
        "",
        "<mn id=\"a\">1</mn><mo id=\"plus\">+</mo><mn id=\"b\">1</mn><mo id=\"comma\">,</mo>\
         <mrow id=\"signed\"><mo id=\"sign\">\u{2212}</mo><mn id=\"c\">1</mn></mrow>\
         <mo id=\"own\" lspace=\"1em\" rspace=\"50%\">=</mo><mn id=\"d\">1</mn>",
    );
    let mut x = 0.0;
    for (id, c, before, after) in [
        ("a", '1', 0.0, 0.0),
        ("plus", '+', 4.0 * em, 4.0 * em),
        ("b", '1', 0.0, 0.0),
        ("comma", ',', 0.0, 3.0 * em),
        ("sign", '\u{2212}', 0.0, 0.0),
        ("c", '1', 0.0, 0.0),
        ("own", '=', SIZE, 2.5 * em),
        ("d", '1', 0.0, 0.0),
    ] {
        let expected = token(&[face.glyph(c)], x + before, UNIT);
        assert_box(shown.at(id), expected, id);
        x += before + expected.width + after;
    }
    assert_box(
        shown.at("signed"),
        Box {
            x: shown.at("sign").x,
            width: (face.glyph('\u{2212}').advance + face.glyph('1').advance) * UNIT,
            ascent: face.glyph('1').top * UNIT,
            descent: -face.glyph('1').bottom * UNIT,
        },
        "a row, whose descent is the least of its children's",
    );

    // 3.2.5 and 3.3.6: a space, and a row put in a box of a stated size.
    let shown = formula(
        &face,
        "",
        "<mspace id=\"gap\" width=\"2em\" height=\"10px\" depth=\"0.5em\"/>\
         <mpadded id=\"box\" width=\"60px\" height=\"50px\" depth=\"5px\" lspace=\"7px\" \
         voffset=\"-3px\"><mn id=\"in\">1</mn></mpadded>\
         <mpadded id=\"plain\"><mi id=\"g\" mathvariant=\"normal\">g</mi></mpadded>",
    );
    let sized = |x: f64, width: f64, ascent: f64, descent: f64| Box {
        x,
        width,
        ascent,
        descent,
    };
    assert_box(
        shown.at("gap"),
        sized(0.0, 2.0 * SIZE, 10.0, 0.5 * SIZE),
        "mspace",
    );
    assert_box(
        shown.at("box"),
        sized(2.0 * SIZE, 60.0, 50.0, 5.0),
        "mpadded",
    );
    assert_eq!(shown.runs("in"), [("1", 2.0 * SIZE + 7.0, -3.0)]);
    let g = token(&[face.glyph('g')], 2.0 * SIZE + 60.0, UNIT);
    assert_box(shown.at("g"), g, "what is in it");
    assert_box(shown.at("plain"), g, "mpadded that states nothing");

    // 3.3.4, 3.3.5 and 3.3.7: a style change scales by the face's percentages
    // (4.5), an error is bordered a pixel round, and a phantom takes its room.
    let shown = formula(
        &face,
        "",
        "<mstyle id=\"one\" scriptlevel=\"+1\"><mn id=\"a\">1</mn>\
         <mstyle scriptlevel=\"+1\"><mn id=\"b\">1</mn></mstyle></mstyle>\
         <mstyle scriptlevel=\"3\"><mn id=\"c\">1</mn></mstyle>\
         <merror id=\"error\"><mn id=\"e\">1</mn></merror>\
         <mphantom><mn>1</mn></mphantom><mn id=\"after\">1</mn>",
    );
    let script = face.constant("scriptPercentScaleDown") / 100.0;
    let script_script = face.constant("scriptScriptPercentScaleDown") / 100.0;
    let digit = face.glyph('1');
    let mut x = 0.0;
    for (id, scale) in [
        ("a", script),
        ("b", script * (script_script / script)),
        ("c", script_script * 0.71),
    ] {
        let expected = token(&[digit], x, UNIT * scale);
        assert_box(shown.at(id), expected, id);
        x += expected.width;
    }
    let inside = token(&[digit], x + 1.0, UNIT);
    assert_box(shown.at("e"), inside, "in the error");
    assert_box(
        shown.at("error"),
        sized(
            x,
            inside.width + 2.0,
            inside.ascent + 1.0,
            inside.descent + 1.0,
        ),
        "merror",
    );
    x += inside.width + 2.0;
    assert_box(
        shown.at("after"),
        token(&[digit], x + inside.width, UNIT),
        "after the phantom",
    );
}

/// 4.5: scripts are scaled by the percentages of the face a formula is set in,
/// which are known once the document's own faces are read: the face it brings,
/// where that is a mathematics face, whatever else the build carries.
#[test]
fn a_documents_own_face_scales_its_scripts() {
    let face = MathFace::committed();
    let sizes = |face: &[u8]| -> Vec<f64> {
        let html = format!(
            "<!DOCTYPE html><title>t</title><style>\
             @font-face {{ font-family: Face; src: url({}) }} math {{ font-family: Face }}\
             body {{ font-size: 40px }}</style>\
             <p><math><mn>1</mn><mstyle scriptlevel=1><mn>2</mn>\
             <mstyle scriptlevel=2><mn>3</mn></mstyle></mstyle></math></p>",
            data_url(face)
        );
        let document = Document::open(html.into_bytes()).expect("an HTML document");
        let text = document.page(0).expect("a page").text();
        let lines = text.lines();
        let mut digits: Vec<(String, f64)> = lines
            .iter()
            .flat_map(|line| &line.chars)
            .map(|c| (c.text.clone(), c.size))
            .collect();
        digits.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(digits.len(), 3, "{digits:?}");
        digits.into_iter().map(|(_, size)| size).collect()
    };
    // Forty pixels are thirty points.
    let scaled = sizes(&face.scaling_scripts_by(50, 30));
    for (found, expected) in scaled.iter().zip([30.0, 15.0, 9.0]) {
        assert!((found - expected).abs() < 1e-3, "{scaled:?}");
    }
    let own = sizes(&face.sfnt);
    let expected = ["scriptPercentScaleDown", "scriptScriptPercentScaleDown"]
        .map(|name| 30.0 * face.constant(name) / 100.0);
    assert!((own[1] - expected[0]).abs() < 1e-3, "{own:?}");
    assert!((own[2] - expected[1]).abs() < 1e-3, "{own:?}");
}
