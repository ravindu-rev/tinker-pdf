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

#![cfg(feature = "html")]
#![cfg_attr(
    not(feature = "full"),
    allow(
        dead_code,
        unused_imports,
        unused_variables,
        reason = "a build that leaves some of the parts out runs the tests of the others"
    )
)]

mod epub_support;
mod mathml_support;
mod written_support;

use std::collections::BTreeMap;

use epub_support::{ocf_zip, OcfEntry};
use mathml_support::face::{data_url, Glyph, Growth, MathFace, Part};
use mathml_support::{drawn, formulas, markup};
use tinker_pdf::epub::ocf::Encryption;
use tinker_pdf::epub::paint::BookMetrics;
use tinker_pdf::epub::read::{read_dom, Context, Resources, Unavailable, UA_STYLESHEET};
use tinker_pdf::epub::{typeface, xhtml, Limits};
use tinker_pdf::{
    ArchiveWarning, DeveloperExtension, Document, ItemKind, OpenOptions, PdfACoverage,
    PdfUaCoverage, StructKid, VectorOptions, VectorScope,
};
use tinker_pdf_css::cascade::ComputedStyle;
use tinker_pdf_css::media::MediaContext;
use tinker_pdf_css::parser::parse as css_parse;
use tinker_pdf_css::property::MathScale;
use tinker_pdf_css::{Budget as CssBudget, NoImports};
use tinker_pdf_layout::metrics::MathGlyph;
use tinker_pdf_layout::{layout, MathRun, Options, Page, TextRun};
use written_support::synthesised;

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

    /// What the element `id` draws itself.
    #[track_caller]
    fn drawn(&self, id: &str) -> impl Iterator<Item = &TextRun> + '_ {
        let anchor = *self.ids.get(id).unwrap_or_else(|| panic!("no #{id}"));
        let own = move |run: &&TextRun| run.anchor == Some(anchor);
        self.page.runs.iter().filter(own)
    }

    /// The rules the element `id` draws.
    #[track_caller]
    fn rules(&self, id: &str) -> Vec<Box> {
        self.drawn(id)
            .filter_map(|run| match run.math {
                Some(MathRun::Rule { height }) => Some(Box {
                    x: run.x - self.origin.0,
                    width: run.width,
                    ascent: self.origin.1 - run.y + height,
                    descent: run.y - self.origin.1,
                }),
                _ => None,
            })
            .collect()
    }

    /// The runs of text of the element `id`: each one's text, its left edge
    /// and how far its baseline is above the formula's.
    #[track_caller]
    fn runs(&self, id: &str) -> Vec<(&str, f64, f64)> {
        self.drawn(id)
            .filter(|run| run.math == Some(MathRun::Text))
            .map(|run| {
                (
                    run.text.as_str(),
                    run.x - self.origin.0,
                    self.origin.1 - run.y,
                )
            })
            .collect()
    }

    /// The glyphs of `face` that draw the one character of the element `id`:
    /// each one's left edge, and how far its baseline is above the formula's.
    #[track_caller]
    fn glyphs(&self, face: &MathFace, id: &str) -> Vec<(u16, f64, f64)> {
        let drawn: Vec<&TextRun> = self
            .drawn(id)
            .filter(|run| !matches!(run.math, Some(MathRun::Rule { .. })))
            .collect();
        let [run] = drawn.as_slice() else {
            panic!("#{id} is drawn as {drawn:?}");
        };
        let (x, up) = (run.x - self.origin.0, self.origin.1 - run.y);
        let Some(MathRun::Grown { parts, .. }) = &run.math else {
            let own = run.text.parse().expect("one character");
            return vec![(face.glyph_of(own), x, up)];
        };
        parts
            .iter()
            .map(|part| {
                let id = match part.glyph {
                    MathGlyph::Glyph { id, .. } => id,
                    MathGlyph::Char(c) => face.glyph_of(c),
                };
                (id, x + part.x, up - part.y)
            })
            .collect()
    }
}

/// `formula`, the inside of a `<math>`, laid out in the face at [`SIZE`]
/// pixels. `attributes` are the `<math>`'s own.
#[track_caller]
fn formula(face: &MathFace, attributes: &str, formula: &str) -> Laid {
    let formula = math(attributes, formula);
    document(face, &format!("<div>{formula}</div>"))
}

/// A `<math>` round `formula`, and before it a strut of no width whose foot is
/// the formula's baseline and left edge.
fn math(attributes: &str, formula: &str) -> String {
    format!(
        "<math xmlns=\"http://www.w3.org/1998/Math/MathML\" {attributes}>\
         <mpadded id=\"origin\" width=\"0px\" height=\"1px\" depth=\"0px\"></mpadded>\
         <mrow id=\"all\">{formula}</mrow></math>"
    )
}

/// `body` laid out on one page, its text and its one formula in the face.
#[track_caller]
fn document(face: &MathFace, body: &str) -> Laid {
    let markup = format!(
        "<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>t</title><style>\
         @font-face {{ font-family: Face; src: url(math.ttf) }}\
         body {{ margin: 0; font-size: {SIZE}px; line-height: 1 }}\
         body, math {{ font-family: Face }}\
         math * {{ background-color: silver }}\
         </style></head><body>{body}</body></html>"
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
        let document = synthesised("scripts of its own face", document);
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

/// A token's box with its left edge at `x` and its baseline `up` from the
/// formula's.
fn placed(token: Box, x: f64, up: f64) -> Box {
    Box {
        x,
        width: token.width,
        ascent: token.ascent + up,
        descent: token.descent - up,
    }
}

/// 3.3.2 and 3.3.3: a fraction's parts and its bar, and a radical's sign, bar
/// and index, in a formula in a line and in a displayed one.
#[test]
fn fractions_and_radicals_are_placed_by_the_constants() {
    let face = MathFace::committed();
    let c = |name: &str| face.constant(name) * UNIT;
    let axis = c("axisHeight");
    let script = face.constant("scriptPercentScaleDown") / 100.0;
    let script_script = face.constant("scriptScriptPercentScaleDown") / 100.0;
    for display in [false, true] {
        let math = if display { "displaystyle=\"true\"" } else { "" };
        let pick = |compact: &str, normal: &str| c(if display { normal } else { compact });

        // In a line a fraction's parts are set as scripts are.
        let unit = if display { UNIT } else { UNIT * script };
        let under = token(&[face.glyph('1'), face.glyph('2')], 0.0, unit);
        let deep = Box {
            x: 0.0,
            width: 30.0,
            ascent: 4.0,
            descent: 40.0,
        };
        for (numerator, over) in [
            (
                "<mi id=\"over\" mathvariant=\"normal\">g</mi>",
                token(&[face.glyph('g')], 0.0, unit),
            ),
            (
                "<mspace id=\"over\" width=\"30px\" height=\"4px\" depth=\"40px\"/>",
                deep,
            ),
        ] {
            let own = c("fractionRuleThickness");
            for (stated, bar) in [
                ("", own),
                ("linethickness=\"250%\"", 2.5 * own),
                ("linethickness=\"9px\"", 9.0),
                ("linethickness=\"0\"", 0.0),
            ] {
                let what = format!("{numerator} over 12, displayed {display}, {stated}");
                let shown = formula(
                    &face,
                    math,
                    &format!(
                        "<mfrac id=\"f\" {stated}>{numerator}<mn id=\"under\">12</mn></mfrac>"
                    ),
                );
                let (up, down) = if bar > 0.0 {
                    // 3.3.2.1.
                    let up = pick(
                        "fractionNumeratorShiftUp",
                        "fractionNumeratorDisplayStyleShiftUp",
                    );
                    let gap = pick("fractionNumeratorGapMin", "fractionNumDisplayStyleGapMin");
                    let up = up.max(axis + bar / 2.0 + gap + over.descent);
                    let down = pick(
                        "fractionDenominatorShiftDown",
                        "fractionDenominatorDisplayStyleShiftDown",
                    );
                    let gap = pick(
                        "fractionDenominatorGapMin",
                        "fractionDenomDisplayStyleGapMin",
                    );
                    (up, down.max(bar / 2.0 + gap + under.ascent - axis))
                } else {
                    // 3.3.2.2.
                    let up = pick("stackTopShiftUp", "stackTopDisplayStyleShiftUp");
                    let down = pick("stackBottomShiftDown", "stackBottomDisplayStyleShiftDown");
                    let gap = (down - under.ascent) + (up - over.descent);
                    let least = pick("stackGapMin", "stackDisplayStyleGapMin");
                    let short = (least - gap).max(0.0);
                    (up + short / 2.0, down + short - short / 2.0)
                };
                let width = over.width.max(under.width);
                // A pixel of padding on each side (3.3.2).
                let left = |part: Box| 1.0 + (width - part.width) / 2.0;
                assert_box(shown.at("over"), placed(over, left(over), up), &what);
                assert_box(shown.at("under"), placed(under, left(under), -down), &what);
                let line = Box {
                    x: 1.0,
                    width,
                    ascent: axis + bar / 2.0,
                    descent: bar / 2.0 - axis,
                };
                let mut whole = Box {
                    x: 0.0,
                    width: width + 2.0,
                    ascent: (up + over.ascent).max(under.ascent - down),
                    descent: (over.descent - up).max(down + under.descent).max(0.0),
                };
                if bar > 0.0 {
                    whole.ascent = whole.ascent.max(line.ascent);
                    whole.descent = whole.descent.max(line.descent);
                    assert_eq!(shown.rules("f").len(), 1, "{what}");
                    assert_box(shown.rules("f")[0], line, &what);
                } else {
                    assert_eq!(shown.rules("f"), [], "{what}");
                }
                assert_box(shown.at("f"), whole, &what);
            }
        }

        // 3.3.3.2: the sign's own glyph is tall enough for an `x`.
        let glyph = face.glyph('\u{1D465}');
        let x = token(&[glyph], 0.0, UNIT);
        let sign = face.glyph('\u{221A}');
        let tall = (sign.top - sign.bottom) * UNIT;
        let bar = c("radicalRuleThickness");
        let extra = c("radicalExtraAscender");
        let gap = pick("radicalVerticalGap", "radicalDisplayStyleVerticalGap");
        assert!(bar + gap + x.ascent + x.descent < tall);
        let ascent = x.ascent + gap + bar + extra;
        let descent = x.descent.max(tall + extra - ascent);
        // The bar's upper edge, and the sign's.
        let top = ascent - extra;
        let radical = |shown: &Laid, at: f64, width: f64, what: &str| {
            let after = at + sign.advance * UNIT;
            assert_box(shown.at("x"), placed(x, after, 0.0), what);
            let runs = shown.runs("r");
            assert_eq!(runs.len(), 1, "{what}");
            let (text, left, up) = runs[0];
            assert_eq!(text, "\u{221A}", "{what}");
            assert!(
                near(left, at) && near(up, top - sign.top * UNIT),
                "{what}: {left} {up}"
            );
            assert_eq!(shown.rules("r").len(), 1, "{what}");
            assert_box(
                shown.rules("r")[0],
                Box {
                    x: after,
                    width,
                    ascent: top,
                    descent: bar - top,
                },
                what,
            );
        };
        let shown = formula(&face, math, "<msqrt id=\"r\"><mi id=\"x\">x</mi></msqrt>");
        // Its base is a row, which clears the lean of the letter it ends in.
        let width = x.width + glyph.italic * UNIT;
        radical(&shown, 0.0, width, "msqrt");
        let whole = Box {
            x: 0.0,
            width: sign.advance * UNIT + width,
            ascent,
            descent,
        };
        assert_box(shown.at("r"), whole, "msqrt");

        // 3.3.3.3: the index, two levels down.
        let shown = formula(
            &face,
            math,
            "<mroot id=\"r\"><mi id=\"x\">x</mi><mn id=\"index\">3</mn></mroot>",
        );
        let index = token(&[face.glyph('3')], 0.0, UNIT * script_script);
        let before = c("radicalKernBeforeDegree").max(0.0);
        let after = c("radicalKernAfterDegree").max(-index.width);
        let percent = face.constant("radicalDegreeBottomRaisePercent") / 100.0;
        // Its foot, so far up from the radical's.
        let raised = percent * (ascent + descent) - descent + index.descent;
        let at = before + index.width + after;
        radical(&shown, at, x.width, "mroot");
        assert_box(shown.at("index"), placed(index, before, raised), "index");
        let whole = Box {
            x: 0.0,
            width: at + sign.advance * UNIT + x.width,
            ascent: ascent.max(raised + index.ascent),
            descent: descent.max(index.descent - raised),
        };
        assert_box(shown.at("r"), whole, "mroot");
    }
}

/// 3.4.1.2 to 3.4.1.4: how far a subscript goes down from its base's baseline
/// and a superscript up.
fn shifts(
    face: &MathFace,
    base: Box,
    sub: Option<Box>,
    sup: Option<Box>,
    cramped: bool,
) -> (f64, f64) {
    let c = |name: &str| face.constant(name) * UNIT;
    let mut down = sub.map_or(0.0, |sub| {
        c("subscriptShiftDown")
            .max(sub.ascent - c("subscriptTopMax"))
            .max(c("subscriptBaselineDropMin") + base.descent)
    });
    let mut up = sup.map_or(0.0, |sup| {
        let own = if cramped {
            "superscriptShiftUpCramped"
        } else {
            "superscriptShiftUp"
        };
        c(own)
            .max(c("superscriptBottomMin") + sup.descent)
            .max(base.ascent - c("superscriptBaselineDropMax"))
    });
    if let (Some(sub), Some(sup)) = (sub, sup) {
        let gap = |down: f64, up: f64| (down - sub.ascent) + (up - sup.descent);
        let least = c("subSuperscriptGapMin");
        if gap(down, up) < least {
            let room = c("superscriptBottomMaxWithSubscript") - (up - sup.descent);
            up += room.min(least - gap(down, up)).max(0.0);
            down += (least - gap(down, up)).max(0.0);
        }
    }
    (down, up)
}

/// The box that holds these, from the first one's start to `end`.
fn holding(parts: &[Box], end: f64) -> Box {
    let most = |of: fn(&Box) -> f64| parts.iter().map(of).fold(f64::NEG_INFINITY, f64::max);
    Box {
        x: 0.0,
        width: end,
        ascent: most(|part| part.ascent),
        descent: most(|part| part.descent),
    }
}

/// 3.4: scripts beside a base, under and over one, and before one, in a
/// formula in a line.
#[test]
fn scripts_and_limits_are_placed_by_the_constants() {
    let face = MathFace::committed();
    let c = |name: &str| face.constant(name) * UNIT;
    let space = c("spaceAfterScript");
    let script = UNIT * face.constant("scriptPercentScaleDown") / 100.0;
    let slanted = face.glyph('\u{1D453}');
    let integral = face.glyph('\u{222B}');
    assert!(slanted.italic > 0.0 && integral.italic > 0.0);
    let g = token(&[face.glyph('g')], 0.0, script);
    let one = token(&[face.glyph('1')], 0.0, script);
    let block = Box {
        x: 0.0,
        width: 20.0,
        ascent: 30.0,
        descent: 0.0,
    };
    let letter = "<mi id=\"base\">f</mi>";
    let large = "<mo id=\"base\" lspace=\"0px\" rspace=\"0px\">\u{222B}</mo>";

    // 3.4.1: the lean of a letter moves the script over it out, and that of a
    // large operator the script under it in.
    for (base, glyph, in_by, out_by) in [
        (letter, slanted, 0.0, slanted.italic * UNIT),
        (large, integral, integral.italic * UNIT, 0.0),
    ] {
        let at = token(&[glyph], 0.0, UNIT);
        for (lower, sub) in [
            ("<mn id=\"sub\">1</mn>", one),
            // So tall that both have to give way.
            ("<mspace id=\"sub\" width=\"20px\" height=\"30px\"/>", block),
        ] {
            for cramped in [false, true] {
                let style = if cramped {
                    "style=\"math-shift: compact\""
                } else {
                    ""
                };
                let upper = "<mi id=\"sup\" mathvariant=\"normal\">g</mi>";
                for (name, scripts, sub, sup) in [
                    ("msub", lower.to_owned(), Some(sub), None),
                    ("msup", upper.to_owned(), None, Some(g)),
                    ("msubsup", format!("{lower}{upper}"), Some(sub), Some(g)),
                ] {
                    let what = format!("<{name} {style}>{base}{scripts}");
                    let shown = formula(
                        &face,
                        "",
                        &format!("<{name} id=\"s\" {style}>{base}{scripts}</{name}>"),
                    );
                    let (down, up) = shifts(&face, at, sub, sup, cramped);
                    let mut parts = vec![at];
                    parts.extend(sub.map(|sub| placed(sub, at.width - in_by, -down)));
                    parts.extend(sup.map(|sup| placed(sup, at.width + out_by, up)));
                    let end = parts[1..]
                        .iter()
                        .map(|part| part.x + part.width)
                        .fold(0.0, f64::max);
                    assert_box(shown.at("base"), at, &what);
                    let mut scripts = parts[1..].iter();
                    if sub.is_some() {
                        assert_box(shown.at("sub"), *scripts.next().expect("one"), &what);
                    }
                    if sup.is_some() {
                        assert_box(shown.at("sup"), *scripts.next().expect("one"), &what);
                    }
                    assert_box(shown.at("s"), holding(&parts, end + space), &what);
                }
            }
        }
    }

    // 3.4.2: under and over a letter, a large operator and an arrow, which is
    // wider than either script. The metrics hold each where it is.
    let arrow = face.glyph('\u{2192}');
    let hat = face.glyph('^');
    for (kind, base, glyph) in [
        ("letter", letter, slanted),
        ("large", large, integral),
        (
            "arrow",
            "<mo id=\"base\" lspace=\"0px\" rspace=\"0px\">\u{2192}</mo>",
            arrow,
        ),
    ] {
        let at = token(&[glyph], 0.0, UNIT);
        let half = at.width / 2.0;
        let lean = if kind == "large" {
            glyph.italic * UNIT / 2.0
        } else {
            0.0
        };
        // How far each baseline is from the base's: past its ink by the shift.
        let (down, room_under) = match kind {
            "large" => (
                c("lowerLimitBaselineDropMin").max(c("lowerLimitGapMin") + one.ascent),
                0.0,
            ),
            "arrow" => (
                c("stretchStackBottomShiftDown").max(c("stretchStackGapAboveMin") + one.ascent),
                0.0,
            ),
            _ => (
                c("underbarVerticalGap") + one.ascent,
                c("underbarExtraDescender"),
            ),
        };
        let (up, room_over) = match kind {
            "large" => (
                c("upperLimitBaselineRiseMin").max(c("upperLimitGapMin") + g.descent),
                0.0,
            ),
            "arrow" => (
                c("stretchStackTopShiftUp").max(c("stretchStackGapBelowMin") + g.descent),
                0.0,
            ),
            _ => (
                c("overbarVerticalGap") + g.descent,
                c("overbarExtraAscender"),
            ),
        };
        let attach = face.glyph('g').accent * script;
        let below = placed(one, -one.width / 2.0 - lean, -(at.descent + down));
        let above = placed(g, lean - attach, at.ascent + up);
        let lower = "<mn id=\"under\">1</mn>";
        let upper = "<mi id=\"over\" mathvariant=\"normal\">g</mi>";
        for (name, scripts, under, over) in [
            ("munder", lower.to_owned(), true, false),
            ("mover", upper.to_owned(), false, true),
            ("munderover", format!("{lower}{upper}"), true, true),
        ] {
            let what = format!("{name} of a {kind}");
            let shown = formula(
                &face,
                "",
                &format!("<{name} id=\"s\">{base}{scripts}</{name}>"),
            );
            // About the middle of the base, and then from the first edge.
            let mut start = -half;
            let mut end = half;
            let (mut ascent, mut descent) = (at.ascent, at.descent);
            for (there, part, over_it, under_it) in [
                (under, below, 0.0, room_under),
                (over, above, room_over, 0.0),
            ] {
                if there {
                    start = start.min(part.x);
                    end = end.max(part.x + part.width);
                    ascent = ascent.max(part.ascent + over_it);
                    descent = descent.max(part.descent + under_it);
                }
            }
            let from_start = |part: Box| Box {
                x: part.x - start,
                ..part
            };
            assert_box(shown.at("base"), placed(at, -half - start, 0.0), &what);
            if under {
                assert_box(shown.at("under"), from_start(below), &what);
            }
            if over {
                assert_box(shown.at("over"), from_start(above), &what);
            }
            let whole = Box {
                x: 0.0,
                width: end - start,
                ascent,
                descent,
            };
            assert_box(shown.at("s"), whole, &what);
        }
    }

    // An accent is not a script smaller, and its foot is as high as the face
    // lets one be: over a low letter where it was drawn to stand, and on a
    // tall one.
    for (letter, glyph) in [("x", '\u{1D465}'), ("f", '\u{1D453}')] {
        let base = token(&[face.glyph(glyph)], 0.0, UNIT);
        let accent = token(&[hat], 0.0, UNIT);
        let foot = base.ascent.max(c("accentBaseHeight"));
        let shown = formula(
            &face,
            "",
            &format!(
                "<mover id=\"s\" accent=\"true\"><mi id=\"base\">{letter}</mi>\
                 <mo id=\"over\" stretchy=\"false\">^</mo></mover>"
            ),
        );
        let left = -hat.accent * UNIT;
        let start = left.min(-base.width / 2.0);
        let end = (left + accent.width).max(base.width / 2.0);
        let base_at = placed(base, -base.width / 2.0 - start, 0.0);
        let accent_at = placed(accent, left - start, foot + accent.descent);
        assert_box(shown.at("base"), base_at, letter);
        assert_box(shown.at("over"), accent_at, letter);
        let whole = Box {
            x: 0.0,
            width: end - start,
            ascent: base
                .ascent
                .max(accent_at.ascent + c("overbarExtraAscender")),
            descent: base.descent.max(accent_at.descent),
        };
        assert_box(shown.at("s"), whole, letter);
    }

    // 3.4.2.1: in a line the limits of a sum are its scripts.
    let sum = |name: &str| {
        formula(
            &face,
            "",
            &format!(
                "<{name} id=\"s\"><mo id=\"base\">\u{2211}</mo><mn id=\"sub\">1</mn>\
                 <mn id=\"sup\">2</mn></{name}>"
            ),
        )
    };
    for id in ["base", "sub", "sup", "s"] {
        assert_eq!(sum("munderover").at(id), sum("msubsup").at(id), "#{id}");
    }

    // 3.4.3: a pair before the base, flush with it, and two after it, all at
    // the shifts of the pair that asks for most.
    let shown = formula(
        &face,
        "",
        "<mmultiscripts id=\"s\"><mi id=\"base\">f</mi>\
         <mn id=\"a\">1</mn><mrow></mrow><mrow></mrow><mi id=\"b\" mathvariant=\"normal\">g</mi>\
         <mprescripts/>\
         <mn id=\"c\">11</mn><mi id=\"d\" mathvariant=\"normal\">g</mi></mmultiscripts>",
    );
    let base = token(&[slanted], 0.0, UNIT);
    let pair = token(&[face.glyph('1'); 2], 0.0, script);
    let empty = Box {
        x: 0.0,
        width: 0.0,
        ascent: 0.0,
        descent: 0.0,
    };
    let (mut down, mut up) = (0.0f64, 0.0f64);
    for (sub, sup) in [(one, empty), (empty, g), (pair, g)] {
        let own = shifts(&face, base, Some(sub), Some(sup), false);
        (down, up) = (down.max(own.0), up.max(own.1));
    }
    let widest = pair.width.max(g.width);
    let base_at = space + widest;
    let after = base_at + base.width;
    let second = after + one.width + space;
    let lean = slanted.italic * UNIT;
    let expected = [
        ("base", placed(base, base_at, 0.0)),
        ("a", placed(one, after, -down)),
        ("b", placed(g, second + lean, up)),
        ("c", placed(pair, base_at - pair.width, -down)),
        ("d", placed(g, base_at - g.width, up)),
    ];
    for (id, at) in expected {
        assert_box(shown.at(id), at, id);
    }
    // The empty scripts are at those shifts too, and reach nowhere.
    let parts: Vec<Box> = expected
        .iter()
        .map(|(_, at)| *at)
        .chain([placed(empty, after, up), placed(empty, second, -down)])
        .collect();
    let end = second + (lean + g.width) + space;
    assert_box(shown.at("s"), holding(&parts, end), "mmultiscripts");
}

/// What draws a character at a size, and the box it is drawn in.
struct Grown {
    /// Each glyph, and where along the axis it starts: its left edge from the
    /// left of the whole, or its ink's lower edge from the foot of it.
    glyphs: Vec<(u16, f64)>,
    whole: Glyph,
}

/// 5.3.2 over a glyph's construction, in design units: itself where it is as
/// large as `target` along the axis, or the first of the sizes that is, or
/// 5.3.1's assembly, or the largest of the sizes.
///
/// The assembly's repetitions are found by trying each number in turn, over the
/// joints that number has.
#[track_caller]
fn grown(face: &MathFace, own: Glyph, along: bool, target: f64) -> Grown {
    let one = |id: u16| Grown {
        glyphs: vec![(id, 0.0)],
        whole: face.measure(id),
    };
    let Growth {
        sizes,
        parts,
        italic,
    } = face.growth(own.id, along);
    if measure(&own, along) >= target {
        return one(own.id);
    }
    if let Some((id, _)) = sizes.iter().find(|(_, size)| *size >= target) {
        return one(*id);
    }
    if parts.is_empty() {
        return one(sizes.last().expect("a size").0);
    }
    let mut times = 0;
    loop {
        let drawn: Vec<Part> = parts
            .iter()
            .flat_map(|part| std::iter::repeat_n(*part, if part.extender { times } else { 1 }))
            .collect();
        times += 1;
        let laid_out: f64 = drawn.iter().map(|part| part.advance).sum();
        let joints = drawn.len().max(1) as f64 - 1.0;
        let meeting = drawn
            .windows(2)
            .map(|pair| pair[0].end.min(pair[1].start))
            .fold(f64::INFINITY, f64::min);
        let least = face.min_overlap.min(meeting);
        if laid_out - least * joints < target {
            continue;
        }
        let overlap = if joints > 0.0 {
            ((laid_out - target) / joints).min(meeting)
        } else {
            0.0
        };
        let mut glyphs = Vec::with_capacity(drawn.len());
        let mut from = 0.0;
        for part in &drawn {
            glyphs.push((part.glyph, from));
            from += part.advance - overlap;
        }
        let size = laid_out - overlap * joints;
        let most = |of: fn(&Glyph) -> f64| {
            let boxes = parts.iter().map(|part| of(&face.measure(part.glyph)));
            boxes.fold(f64::NEG_INFINITY, f64::max)
        };
        let (advance, top, bottom) = if along {
            (size, most(|box_| box_.top), -most(|box_| -box_.bottom))
        } else {
            (most(|box_| box_.advance), size, 0.0)
        };
        return Grown {
            glyphs,
            whole: Glyph {
                id: 0,
                advance,
                top,
                bottom,
                italic: *italic,
                accent: advance / 2.0,
            },
        };
    }
}

/// How large a glyph is along an axis.
fn measure(glyph: &Glyph, along: bool) -> f64 {
    if along {
        glyph.advance
    } else {
        glyph.top - glyph.bottom
    }
}

/// Sizes to ask of a glyph, in design units: one it is already, one between
/// each of the face's sizes and the next, and four past the last.
#[track_caller]
fn targets(face: &MathFace, own: Glyph, along: bool) -> Vec<f64> {
    let mut last = measure(&own, along);
    let mut out = vec![last * 0.7];
    for (_, size) in &face.growth(own.id, along).sizes {
        if *size > last {
            out.push((last + size) / 2.0);
            last = *size;
        }
    }
    out.extend([1.1, 1.6, 2.7, 4.2].map(|by| last * by));
    out
}

#[track_caller]
fn assert_glyphs(found: &[(u16, f64, f64)], expected: &[(u16, f64, f64)], what: &str) {
    let same = found.len() == expected.len()
        && found
            .iter()
            .zip(expected)
            .all(|(a, b)| a.0 == b.0 && near(a.1, b.1) && near(a.2, b.2));
    assert!(same, "{what}: found {found:?}, expected {expected:?}");
}

/// One character of a line, and the space an operator has on either side, in
/// eighteenths of an em.
type Token = (char, Option<f64>);

/// A row of one character tokens (3.3.1.2): where each is, and the row's box.
/// An operator has `space` eighteenths of an em either side of it, and what is
/// no operator none.
fn line_of(face: &MathFace, tokens: &[Token]) -> (Vec<f64>, Box) {
    let (mut at, mut lean) = (0.0, 0.0);
    let mut places = Vec::new();
    let (mut ascent, mut descent) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
    for (c, space) in tokens {
        let glyph = face.glyph(*c);
        let slanted = space.is_none() && glyph.italic != 0.0;
        let space = space.unwrap_or(0.0) * SIZE / 18.0;
        if !slanted {
            at += lean;
        }
        places.push(at + space);
        at += 2.0 * space + glyph.advance * UNIT;
        lean = if slanted { glyph.italic * UNIT } else { 0.0 };
        ascent = f64::max(ascent, glyph.top * UNIT);
        descent = f64::max(descent, -glyph.bottom * UNIT);
    }
    let whole = Box {
        x: 0.0,
        width: at + lean,
        ascent,
        descent,
    };
    (places, whole)
}

/// 3.5: a table's columns are as wide as the widest of their entries and its
/// padding, an entry is in the middle of its columns with its baseline on its
/// row's, and the middle of the table is on the math axis, where the fence
/// round it is drawn from.
#[test]
fn tables_centre_on_the_math_axis() {
    let face = MathFace::committed();
    let axis = face.constant("axisHeight") * UNIT;
    // Each entry by its tokens, in a table of two columns whose last row is one
    // entry over both.
    let sum = [('\u{1D453}', None), ('+', Some(4.0)), ('\u{1D454}', None)];
    let rows: [&[&[Token]]; 3] = [
        &[&[('1', None)], &sum],
        &[&[('\u{222B}', Some(3.0)), ('2', None)], &[('g', None)]],
        &[&[('y', None), ('=', Some(5.0)), ('3', None)]],
    ];
    let markup: String = rows
        .iter()
        .enumerate()
        .map(|(r, entries)| {
            let entries: String = entries
                .iter()
                .enumerate()
                .map(|(c, tokens)| {
                    let span = if r == 2 { "columnspan=\"2\"" } else { "" };
                    let tokens: String = tokens
                        .iter()
                        .enumerate()
                        .map(|(n, (c_, space))| {
                            let id = format!("t{r}{c}{n}");
                            match space {
                                Some(_) => format!("<mo id=\"{id}\">{c_}</mo>"),
                                None => {
                                    format!("<mi mathvariant=\"normal\" id=\"{id}\">{c_}</mi>")
                                }
                            }
                        })
                        .collect();
                    format!("<mtd id=\"c{r}{c}\" {span}>{tokens}</mtd>")
                })
                .collect();
            format!("<mtr id=\"r{r}\">{entries}</mtr>")
        })
        .collect();
    let shown = formula(
        &face,
        "displaystyle=\"true\"",
        &format!(
            "<mi id=\"before\">m</mi><mtable id=\"table\">{markup}</mtable><mo id=\"after\">)</mo>"
        ),
    );

    // The padding of an entry: half an `ex` over and under it, an `ex` being
    // half an em, and four tenths of an em beside it.
    let (over, beside) = (SIZE / 4.0, 0.4 * SIZE);
    let lines: Vec<Vec<(Vec<f64>, Box)>> = rows
        .iter()
        .map(|entries| {
            entries
                .iter()
                .map(|tokens| line_of(&face, tokens))
                .collect()
        })
        .collect();
    let columns = [0, 1].map(|c| {
        let widest = f64::max(lines[0][c].1.width, lines[1][c].1.width);
        widest + 2.0 * beside
    });
    let both = columns[0] + columns[1];
    assert!(lines[2][0].1.width + 2.0 * beside < both);
    let extents: Vec<(f64, f64)> = lines
        .iter()
        .map(|entries| {
            entries.iter().fold(
                (f64::NEG_INFINITY, f64::NEG_INFINITY),
                |(ascent, descent), (_, line)| (ascent.max(line.ascent), descent.max(line.descent)),
            )
        })
        .collect();
    let heights: Vec<f64> = extents
        .iter()
        .map(|(ascent, descent)| ascent + descent + 2.0 * over)
        .collect();
    let tall: f64 = heights.iter().sum();

    let before = face.glyph('\u{1D45A}');
    let left = (before.advance + before.italic) * UNIT;
    let table = Box {
        x: left,
        width: both,
        ascent: axis + tall / 2.0,
        descent: tall / 2.0 - axis,
    };
    assert_box(shown.at("table"), table, "the table");
    let mut top = table.ascent;
    for (r, entries) in lines.iter().enumerate() {
        let row = Box {
            ascent: top,
            descent: heights[r] - top,
            ..table
        };
        assert_box(shown.at(&format!("r{r}")), row, "a row");
        let baseline = top - over - extents[r].0;
        for (c, (places, line)) in entries.iter().enumerate() {
            let (x, width) = match (r, c) {
                (2, _) => (left, both),
                (_, 0) => (left, columns[0]),
                _ => (left + columns[0], columns[1]),
            };
            assert_box(
                shown.at(&format!("c{r}{c}")),
                Box { x, width, ..row },
                "an entry",
            );
            for (n, (place, (glyph, _))) in places.iter().zip(rows[r][c]).enumerate() {
                let x = x + (width - line.width) / 2.0 + place;
                assert_box(
                    shown.at(&format!("t{r}{c}{n}")),
                    placed(token(&[face.glyph(*glyph)], x, UNIT), x, baseline),
                    &format!("{glyph} of an entry"),
                );
            }
        }
        top -= heights[r];
    }

    // The fence covers it, and so is even about the middle of it.
    let Grown { glyphs, whole } = grown(&face, face.glyph(')'), false, tall / UNIT);
    let half = (whole.top - whole.bottom) * UNIT / 2.0;
    let x = left + both;
    let fence = Box {
        x,
        width: whole.advance * UNIT,
        ascent: axis + half,
        descent: half - axis,
    };
    assert_box(shown.at("after"), fence, "the fence beside it");
    let expected: Vec<_> = glyphs
        .iter()
        .map(|(id, from)| {
            let foot = axis - half + from * UNIT;
            (*id, x, foot - face.measure(*id).bottom * UNIT)
        })
        .collect();
    assert_glyphs(
        &shown.glyphs(&face, "after"),
        &expected,
        "the fence beside it",
    );

    // MathML 3's alignment and spacing: the two sides of an equation meet at
    // its sign.
    let shown = formula(
        &face,
        "",
        "<mtable columnalign=\"right left\" columnspacing=\"0em\">\
         <mtr><mtd><mn id=\"a\">12</mn></mtd>\
         <mtd><mo id=\"b\">=</mo><mn>3</mn></mtd></mtr>\
         <mtr><mtd><mn id=\"c\">1</mn></mtd><mtd><mn id=\"d\">2</mn></mtd></mtr></mtable>",
    );
    let digit = face.glyph('1').advance * UNIT;
    let meet = beside + 2.0 * digit;
    for (id, x) in [
        ("a", beside),
        ("c", beside + digit),
        ("b", meet + 5.0 * SIZE / 18.0),
        ("d", meet),
    ] {
        assert!(
            near(shown.at(id).x, x),
            "{id} at {}, not {x}",
            shown.at(id).x
        );
    }
}

/// 2.1.1 and CSS 2.2 §9.2.2: a formula in a line is one piece of it whose
/// baseline is the line's, and the line is as tall as it needs; one displayed as
/// a block is in the middle of a line of its own, no taller than itself.
#[test]
fn an_inline_formula_sits_on_the_lines_baseline() {
    let face = MathFace::committed();
    let fraction = "<mfrac id=\"half\"><mn id=\"over\">1</mn><mn id=\"under\">2</mn></mfrac>\
                    <mi id=\"x\">x</mi>";
    let shown = document(
        &face,
        &format!("<div>ab{}cd</div><div>ef</div>", math("", fraction)),
    );
    let text = |shown: &Laid, text: &str| -> (f64, f64) {
        let mut runs = shown.page.runs.iter().filter(|run| run.math.is_none());
        let run = runs.find(|run| run.text == text);
        let run = run.unwrap_or_else(|| panic!("no {text}"));
        (run.x, run.y)
    };
    let advance =
        |text: &str| -> f64 { text.chars().map(|c| face.glyph(c).advance).sum::<f64>() * UNIT };
    let c = |name: &str| face.constant(name) * UNIT;
    // A line of text is as tall as its size, the face's own height centred on
    // it.
    let (ascent, descent) = face.line();
    let above = (ascent + (1000.0 - (ascent + descent)) / 2.0) * UNIT;
    let below = SIZE - above;
    // The fraction's: each half's baseline is its shift from the formula's, or
    // as much further as the gap to the bar asks (3.3.2.2), over its script
    // size, and its bar is on the axis.
    let script = UNIT * face.constant("scriptPercentScaleDown") / 100.0;
    let (over, under) = (face.glyph('1'), face.glyph('2'));
    let bar = c("fractionRuleThickness");
    let up = f64::max(
        c("fractionNumeratorShiftUp"),
        c("axisHeight") + bar / 2.0 + c("fractionNumeratorGapMin") - over.bottom * script,
    );
    let down = f64::max(
        c("fractionDenominatorShiftDown"),
        under.top * script + c("fractionDenominatorGapMin") + bar / 2.0 - c("axisHeight"),
    );
    let reach = (up + over.top * script, down - under.bottom * script);
    assert!(
        reach.0 > above && reach.1 > below,
        "it is taller than the text"
    );

    let (x, baseline) = text(&shown, "ab");
    assert!(near(x, 0.0) && near(baseline, reach.0), "{x}, {baseline}");
    let (x, y) = shown.origin;
    assert!(near(x, advance("ab")) && near(y, baseline), "{x}, {y}");
    // A pixel either side of the fraction, then the letter.
    let half = 2.0 + f64::max(over.advance, under.advance) * script;
    let letter = face.glyph('\u{1D465}');
    assert_box(
        shown.at("x"),
        token(&[letter], half, UNIT),
        "a letter after it, on the line's baseline",
    );
    let (over, under) = (shown.runs("over")[0].2, shown.runs("under")[0].2);
    assert!(near(over, up) && near(under, -down), "{over}, {under}");
    // The letter leans past its advance, which the row it ends and the formula
    // that row ends are each wider by (3.3.1.2).
    let ended = (letter.advance + 2.0 * letter.italic) * UNIT;
    let whole = half + ended;
    let (x, y) = text(&shown, "cd");
    assert!(
        near(x, advance("ab") + whole) && near(y, baseline),
        "{x}, {y}"
    );
    let (_, y) = text(&shown, "ef");
    assert!(near(y, baseline + reach.1 + above), "{y}");

    // As a block, between two lines of text.
    let shown = document(
        &face,
        &format!(
            "<div>ab</div>{}<div>ef</div>",
            math("display=\"block\"", "<mi id=\"x\">x</mi>")
        ),
    );
    let (x, y) = shown.origin;
    // The strut before it is a pixel tall, which the letter is taller than.
    assert!(letter.top * UNIT > 1.0);
    assert!(near(x, (2000.0 - ended) / 2.0), "{x}");
    assert!(near(y, SIZE + letter.top * UNIT), "{y}");
    let (_, after) = text(&shown, "ef");
    let foot = f64::max(-letter.bottom * UNIT, 0.0);
    assert!(near(after, y + foot + above), "{after}");
}

/// 5.3 and 3.2.4.3: a stretched operator is the glyph or the assembly the
/// face's table has for what it covers, across the line and along it, centred
/// on it.
#[test]
fn a_stretched_operator_is_the_variant_or_assembly_its_target_asks_for() {
    let face = MathFace::committed();
    let axis = face.constant("axisHeight");
    let mut built = 0;

    // Across the line, each beside a strut that asks for the size: a fence is
    // even about the axis, whichever side of it asks, and an arrow is not.
    for (c, even) in [
        ('(', true),
        ('{', true),
        ('\u{2016}', true),
        ('\u{230A}', true),
        ('\u{27E8}', true),
        ('\u{2191}', false),
    ] {
        let own = face.glyph(c);
        let least = own.top - own.bottom;
        let sizes = targets(&face, own, false);
        // How far above the baseline and below it each strut reaches.
        let struts: Vec<(f64, f64)> = sizes
            .iter()
            .enumerate()
            .map(|(n, size)| match (even, n % 2) {
                (true, 0) => (size / 2.0 + axis, 0.0),
                (true, _) => (0.0, size / 2.0 - axis),
                (false, _) => (size * 0.7, size * 0.3),
            })
            .collect();
        let rows: String = struts
            .iter()
            .enumerate()
            .map(|(n, (height, depth))| {
                // A space by itself would leave the row an operator, which the
                // rest of the formula would stretch: with no scripts it is a
                // base like any other.
                format!(
                    "<mrow><mo id=\"o{n}\" lspace=\"0px\" rspace=\"0px\">{c}</mo>\
                     <mmultiscripts><mspace width=\"10px\" height=\"{}px\" depth=\"{}px\"/>\
                     </mmultiscripts></mrow>",
                    height * UNIT,
                    depth * UNIT
                )
            })
            .collect();
        let shown = formula(&face, "", &rows);
        let mut x = 0.0;
        for (n, size) in sizes.iter().enumerate() {
            let what = format!("{c} over {size}");
            // No smaller than its own glyph, which `minsize` is all of.
            let target = size.max(least);
            let Grown { glyphs, whole } = grown(&face, own, false, target);
            built += usize::from(glyphs.len() > 1);
            // How far the middle of what it covers is above the baseline.
            let middle = if even {
                axis
            } else {
                (size * 0.7 - axis) * target / size + axis - target / 2.0
            };
            let tall = whole.top - whole.bottom;
            let foot = middle - tall / 2.0;
            let expected = Box {
                x,
                width: whole.advance * UNIT,
                ascent: (foot + tall) * UNIT,
                descent: -foot * UNIT,
            };
            assert_box(shown.at(&format!("o{n}")), expected, &what);
            let expected: Vec<_> = glyphs
                .iter()
                .map(|(id, from)| (*id, x, (foot + from - face.measure(*id).bottom) * UNIT))
                .collect();
            assert_glyphs(&shown.glyphs(&face, &format!("o{n}")), &expected, &what);
            x += whole.advance * UNIT + 10.0;
        }
    }

    // Along it, over a strut as wide as the size or under it: from the middle of
    // the strut by its own accent, or by half its width. The last is one the
    // dictionary has no word of, and so stretches when it is told to.
    for (c, over) in [
        ('\u{2192}', true),
        ('\u{2190}', false),
        ('\u{23DE}', true),
        ('\u{23DF}', false),
        ('\u{302}', true),
        ('\u{20D7}', true),
    ] {
        let own = face.glyph(c);
        let sizes = targets(&face, own, true);
        let name = if over { "mover" } else { "munder" };
        let accent = if over { "accent" } else { "accentunder" };
        let stacks: String = sizes
            .iter()
            .enumerate()
            .map(|(n, size)| {
                format!(
                    "<{name} {accent}=\"true\">\
                     <mspace id=\"s{n}\" width=\"{}px\" height=\"10px\"/>\
                     <mo id=\"o{n}\" stretchy=\"true\">{c}</mo></{name}>",
                    size * UNIT
                )
            })
            .collect();
        let shown = formula(&face, "", &stacks);
        for (n, size) in sizes.iter().enumerate() {
            let what = format!("{c} along {size}");
            let Grown { glyphs, whole } = grown(&face, own, true, *size);
            built += usize::from(glyphs.len() > 1);
            let strut = shown.at(&format!("s{n}"));
            assert!(near(strut.width, size * UNIT), "{what}");
            let middle = strut.x + strut.width / 2.0;
            let (x, up) = if over {
                // Its foot is where an accent's may be, the strut being lower.
                let foot = face.constant("accentBaseHeight") * UNIT;
                assert!(foot > 10.0);
                (middle - whole.accent * UNIT, foot - whole.bottom * UNIT)
            } else {
                (middle - whole.advance * UNIT / 2.0, -whole.top * UNIT)
            };
            let own_box = token(&[whole], x, UNIT);
            let expected = placed(own_box, x, up);
            assert_box(shown.at(&format!("o{n}")), expected, &what);
            let expected: Vec<_> = glyphs
                .iter()
                .map(|(id, from)| (*id, x + from * UNIT, up))
                .collect();
            assert_glyphs(&shown.glyphs(&face, &format!("o{n}")), &expected, &what);
        }
    }

    // A radical's sign, over what it covers with the gap and the bar, which it
    // hangs from (3.3.3.2).
    let c = |name: &str| face.constant(name) * UNIT;
    let sign = face.glyph('\u{221A}');
    let sizes = targets(&face, sign, false);
    let above = c("radicalRuleThickness") + c("radicalVerticalGap");
    let radicals: String = sizes
        .iter()
        .enumerate()
        .map(|(n, size)| {
            format!(
                "<msqrt id=\"r{n}\"><mspace width=\"10px\" height=\"{}px\" depth=\"1px\"/></msqrt>",
                size * UNIT - above - 1.0
            )
        })
        .collect();
    let shown = formula(&face, "", &radicals);
    let mut x = 0.0;
    for (n, size) in sizes.iter().enumerate() {
        let what = format!("a radical over {size}");
        let Grown { glyphs, whole } = grown(&face, sign, false, *size);
        built += usize::from(glyphs.len() > 1);
        let tall = (whole.top - whole.bottom) * UNIT;
        // The bar's upper edge.
        let top = size * UNIT - 1.0;
        let ascent = top + c("radicalExtraAscender");
        let expected = Box {
            x,
            width: whole.advance * UNIT + 10.0,
            ascent,
            descent: (tall - top).max(1.0),
        };
        assert_box(shown.at(&format!("r{n}")), expected, &what);
        let expected: Vec<_> = glyphs
            .iter()
            .map(|(id, from)| {
                let foot = top - tall + from * UNIT;
                (*id, x, foot - face.measure(*id).bottom * UNIT)
            })
            .collect();
        assert_glyphs(&shown.glyphs(&face, &format!("r{n}")), &expected, &what);
        x += whole.advance * UNIT + 10.0;
    }
    assert!(built > 40, "{built} of them are assemblies");
}

/// 3.2.4.3's large operators, in a displayed formula and not in one in a line,
/// with their limits and their scripts by the glyph that is drawn.
#[test]
fn large_operators_take_the_display_size() {
    let face = MathFace::committed();
    let c = |name: &str| face.constant(name) * UNIT;
    let least = face.constant("displayOperatorMinHeight");
    let script = UNIT * face.constant("scriptPercentScaleDown") / 100.0;
    let one = token(&[face.glyph('1')], 0.0, script);
    let g = token(&[face.glyph('g')], 0.0, script);
    let attach = face.glyph('g').accent * script;
    let mut reaching = 0;
    for sign in ['\u{2211}', '\u{220F}', '\u{22C3}', '\u{222B}', '\u{222E}'] {
        let own = face.glyph(sign);
        let sizes = &face.growth(own.id, false).sizes;
        let tall = sizes.iter().find(|(_, size)| *size >= least);
        reaching += usize::from(tall.is_some());
        let (large, _) = tall
            .or_else(|| sizes.iter().rev().find(|(id, _)| *id != own.id))
            .expect("a larger one");
        let large = face.measure(*large);
        assert!(measure(&large, false) > measure(&own, false), "{sign}");

        let operator = format!("<mo id=\"o\" lspace=\"0px\" rspace=\"0px\">{sign}</mo>");
        for (display, stated, drawn) in [
            (true, "", large),
            (true, "largeop=\"false\"", own),
            (false, "", own),
        ] {
            let what = format!("{sign}, displayed {display}, {stated}");
            let math = format!("displaystyle=\"{display}\"");
            let operator = operator.replace("<mo ", &format!("<mo {stated} "));
            let shown = formula(&face, &math, &operator);
            assert_box(shown.at("o"), token(&[drawn], 0.0, UNIT), &what);
            assert_glyphs(&shown.glyphs(&face, "o"), &[(drawn.id, 0.0, 0.0)], &what);
        }

        // 3.4.2.3 and 3.4.2.4: under and over the middle of it, each moved by
        // half its lean.
        let at = token(&[large], 0.0, UNIT);
        let lean = large.italic * UNIT;
        let shown = formula(
            &face,
            "displaystyle=\"true\"",
            &format!(
                "<munderover id=\"s\">{operator}<mn id=\"under\">1</mn>\
                 <mi id=\"over\" mathvariant=\"normal\">g</mi></munderover>"
            ),
        );
        let down = c("lowerLimitBaselineDropMin").max(c("lowerLimitGapMin") + one.ascent);
        let up = c("upperLimitBaselineRiseMin").max(c("upperLimitGapMin") + g.descent);
        let middle = at.width / 2.0;
        let under = placed(
            one,
            middle - lean / 2.0 - one.width / 2.0,
            -(at.descent + down),
        );
        let over = placed(g, middle + lean / 2.0 - attach, at.ascent + up);
        let start = under.x.min(over.x).min(0.0);
        for (id, part) in [("o", at), ("under", under), ("over", over)] {
            let x = part.x - start;
            assert_box(shown.at(id), Box { x, ..part }, &format!("{sign}: {id}"));
        }

        // 3.4.1: a script under it is brought in by the whole of it.
        let shown = formula(
            &face,
            "displaystyle=\"true\"",
            &format!(
                "<msubsup>{operator}<mn id=\"sub\">1</mn>\
                 <mi id=\"sup\" mathvariant=\"normal\">g</mi></msubsup>"
            ),
        );
        let (down, up) = shifts(&face, at, Some(one), Some(g), false);
        assert_box(shown.at("sub"), placed(one, at.width - lean, -down), "sub");
        assert_box(shown.at("sup"), placed(g, at.width, up), "sup");
    }
    assert!(reaching > 0 && reaching < 5, "some have one that tall");
}

/// A formula is laid out once, while it is found how wide what it is in is to be. What is
/// positioned in a box in it goes by its containing block as that is in the end, in the
/// formula or round it (CSS 2.2 §10.3.7, §10.6.4).
#[test]
fn what_is_positioned_in_a_formulas_box_goes_by_its_containing_block() {
    let face = MathFace::committed();
    let shown = |inside: &str, round: &str| {
        let formula = format!(
            "<mi>x</mi><mtext><span id=\"in\" style=\"display: inline-block; {inside}\">ab\
             <span id=\"away\" style=\"position: absolute; right: 0; bottom: 0; width: 50%; \
             height: 50%\"></span></span></mtext>"
        );
        document(
            &face,
            &format!(
                "<div id=\"round\" style=\"float: left; padding: 7px 0 0 90px; \
                 background-color: silver; {round}\">{}</div>",
                math("", &formula)
            ),
        )
    };
    let relative = "position: relative";
    for (shown, of) in [
        (shown(relative, relative), "in"),
        (shown("", relative), "round"),
    ] {
        let (away, block) = (shown.at("away"), shown.at(of));
        let half = (block.ascent + block.descent) / 2.0;
        let expected = Box {
            x: block.x + block.width / 2.0,
            width: block.width / 2.0,
            ascent: half - block.descent,
            descent: block.descent,
        };
        assert_box(away, expected, of);
    }
}

/// UAX #9's L4: a formula read from the right is drawn with mirror images. A
/// fence's is the other fence, and a radical's, which is no character, the
/// glyph the face puts in its place; each grows as itself, and the bar runs to
/// the left of the sign.
#[test]
fn a_formula_read_from_the_right_is_drawn_facing_left() {
    let face = MathFace::committed();
    let c = |name: &str| face.constant(name) * UNIT;
    let fence = face.glyph(')');
    let radical = face.glyph_of('\u{221A}');
    let sign = face.measure(face.facing_left(radical));
    assert_ne!(sign.id, radical);
    let above = c("radicalRuleThickness") + c("radicalVerticalGap");
    let mut built = 0;
    // Each its own glyph, one of the sizes, and two assemblies.
    for size in [500.0, 1500.0, 5000.0, 9000.0] {
        let height = (size / 2.0 + face.constant("axisHeight")) * UNIT;
        let inside = size * UNIT - above - 1.0;
        let shown = formula(
            &face,
            "dir=\"rtl\"",
            &format!(
                "<mrow id=\"row\"><mo id=\"o\" lspace=\"0px\" rspace=\"0px\">(</mo>\
                 <mmultiscripts><mspace width=\"10px\" height=\"{height}px\"/></mmultiscripts>\
                 </mrow><msqrt id=\"r\"><mspace width=\"10px\" height=\"{inside}px\" \
                 depth=\"1px\"/></msqrt>"
            ),
        );
        // The fence opens the row at its right end.
        let least = measure(&fence, false);
        let Grown { glyphs, whole } = grown(&face, fence, false, size.max(least));
        built += usize::from(glyphs.len() > 1);
        let row = shown.at("row");
        let at = shown.at("o");
        assert!(near(at.width, whole.advance * UNIT));
        assert!(near(at.x, row.x + 10.0));
        let foot = face.constant("axisHeight") - measure(&whole, false) / 2.0;
        let expected: Vec<_> = glyphs
            .iter()
            .map(|(id, from)| (*id, at.x, (foot + from - face.measure(*id).bottom) * UNIT))
            .collect();
        assert_glyphs(&shown.glyphs(&face, "o"), &expected, "the fence");

        let Grown { glyphs, whole } = grown(&face, sign, false, size);
        built += usize::from(glyphs.len() > 1);
        let at = shown.at("r");
        assert!(near(at.width, whole.advance * UNIT + 10.0));
        let bar = shown.rules("r")[0];
        assert!(near(bar.x, at.x) && near(bar.width, 10.0), "{bar:?}");
        let foot = bar.ascent - measure(&whole, false) * UNIT;
        let expected: Vec<_> = glyphs
            .iter()
            .map(|(id, from)| {
                let up = foot + (from - face.measure(*id).bottom) * UNIT;
                (*id, at.x + 10.0, up)
            })
            .collect();
        assert_glyphs(&shown.glyphs(&face, "r"), &expected, "the radical");
    }
    assert_eq!(built, 4);
}

/// What an operator is drawn with is one character to a reader, whether that
/// is a glyph of another size or a dozen of its parts, and the content of its
/// own element.
#[test]
fn a_grown_operator_reads_as_itself_and_is_its_elements_own() {
    let face = MathFace::committed();
    let source = "<math><mrow><mo>(</mo><mspace width=\"4px\" height=\"200px\" depth=\"150px\"/>\
                  <mo>)</mo></mrow><mrow><mo>[</mo>\
                  <mspace width=\"4px\" height=\"30px\" depth=\"25px\"/><mo>]</mo></mrow>\
                  <mover><mspace width=\"150px\"/><mo>\u{2192}</mo></mover></math>";
    let html = format!(
        "<!DOCTYPE html><title>t</title><style>\
         @font-face {{ font-family: Face; src: url({}) }} math {{ font-family: Face }}\
         body {{ font-size: {SIZE}px }}</style><p>{source}</p>",
        data_url(&face.sfnt)
    );
    let document = Document::open(html.into_bytes()).expect("an HTML document");
    let document = synthesised("grown operators", document);
    let page = document.page(0).expect("a page");
    let mut said: Vec<char> = page.text().plain_text().chars().collect();
    said.retain(|c| !c.is_whitespace());
    said.sort_unstable();
    assert_eq!(said, ['(', ')', '[', ']', '\u{2192}']);
    let formulas = formulas(&document);
    assert_eq!(formulas.len(), 1);
    assert_eq!(markup(&document, &formulas[0]), source);
}

/// A bar is drawn in its element's colour, where its element's structure has
/// it, over the gap the constants leave above it; and a formula that draws
/// nothing else is a formula still.
#[test]
fn a_rule_is_drawn_and_tagged_as_its_elements_own() {
    let face = MathFace::committed();
    let html = format!(
        "<!DOCTYPE html><title>t</title><style>\
         @font-face {{ font-family: Face; src: url({}) }} math {{ font-family: Face }}\
         body {{ font-size: {SIZE}px }}</style>\
         <p><math><mfrac mathcolor=\"#ff0000\"><mn>3</mn><mn>12</mn></mfrac></math></p>\
         <p><math><mfrac><mspace width=\"10px\"/><mspace width=\"24px\"/></mfrac></math></p>",
        data_url(&face.sfnt)
    );
    let document = Document::open(html.into_bytes()).expect("an HTML document");
    let document = synthesised("two fractions", document);
    let page = document.page(0).expect("a page");
    let shown = page.vector_data(&VectorOptions::default());
    let fills: Vec<_> = shown
        .items
        .iter()
        .filter(|item| item.kind == ItemKind::Fill)
        .collect();
    assert_eq!(fills.len(), 2, "two bars");

    // Where the numerator's baseline is, and so the formula's.
    let c = |name: &str| face.constant(name) * UNIT;
    let script = UNIT * face.constant("scriptPercentScaleDown") / 100.0;
    let over = token(&[face.glyph('3')], 0.0, script);
    let under = token(&[face.glyph('1'), face.glyph('2')], 0.0, script);
    let bar = c("fractionRuleThickness");
    let (axis, gap) = (c("axisHeight"), c("fractionNumeratorGapMin"));
    let up = c("fractionNumeratorShiftUp").max(axis + bar / 2.0 + gap + over.descent);
    let text = page.text();
    let three = text
        .blocks()
        .iter()
        .flat_map(|block| &block.lines)
        .flat_map(|line| &line.chars)
        .find(|c| c.text == "3")
        .expect("the numerator");
    // Three quarters of a point to a pixel.
    let points = |pixels: f64| pixels * 0.75;
    let left = three.origin.0 - points((under.width - over.width) / 2.0);
    let baseline = three.origin.1 - points(up);
    let expected = (
        left,
        baseline + points(axis - bar / 2.0),
        left + points(under.width),
        baseline + points(axis + bar / 2.0),
    );
    let found = fills[0].bbox.expect("a box");
    let same = (found.0 - expected.0).abs() < 1e-3
        && (found.1 - expected.1).abs() < 1e-3
        && (found.2 - expected.2).abs() < 1e-3
        && (found.3 - expected.3).abs() < 1e-3;
    assert!(same, "found {found:?}, expected {expected:?}");
    let paint = fills[0].fill.as_ref().expect("a paint");
    assert_eq!(paint.light, [255, 0, 0]);

    // Each is the content of its `mfrac`, by the sequence it is drawn in.
    let formulas = formulas(&document);
    assert_eq!(formulas.len(), 2);
    for (formula, fill) in formulas.iter().zip(&fills) {
        let mcid = fill
            .scopes
            .iter()
            .rev()
            .find_map(|scope| match &shown.scopes[*scope] {
                VectorScope::Marked { mcid, .. } => *mcid,
                _ => None,
            })
            .expect("marked content");
        let StructKid::Element(math) = &formula.kids[0] else {
            panic!("a formula encloses its math: {formula:?}");
        };
        let StructKid::Element(fraction) = &math.kids[0] else {
            panic!("a math holds its fraction: {math:?}");
        };
        assert_eq!(fraction.raw_type, "mfrac");
        assert!(
            fraction
                .kids
                .iter()
                .any(|kid| matches!(kid, StructKid::Content { mcid: own, .. } if *own == mcid)),
            "{fraction:?} has no {mcid}"
        );
    }
}

/// Where `½ + 3` has what it draws, from its left edge on its baseline.
struct Drawing {
    /// Each character with its left edge, how far up it is and its size.
    glyphs: Vec<(char, f64, f64, f64)>,
    /// The bar's left, right, foot and top.
    bar: [f64; 4],
    width: f64,
}

/// What `½ + 3` is set by, everything in ems.
struct Numbers {
    /// Each character's advance, and how far its ink reaches up and down.
    glyphs: BTreeMap<char, (f64, f64, f64)>,
    /// A script's size, the axis and the bar.
    script: f64,
    axis: f64,
    bar: f64,
    /// In a line, and displayed: how far up the numerator goes at least, how
    /// far down the denominator, and what is between either and the bar.
    least: [(f64, f64, f64); 2],
}

impl Numbers {
    /// Those of the committed face: its `MATH` table's.
    fn of(face: &MathFace) -> Numbers {
        let c = |name: &str| face.constant(name) / 1000.0;
        // One gap is the other in this face, each way up.
        for (over, under) in [
            ("fractionNumeratorGapMin", "fractionDenominatorGapMin"),
            (
                "fractionNumDisplayStyleGapMin",
                "fractionDenomDisplayStyleGapMin",
            ),
        ] {
            assert_eq!(c(over), c(under));
        }
        Numbers {
            glyphs: "123+"
                .chars()
                .map(|character| {
                    let glyph = face.glyph(character);
                    let ems = [glyph.advance, glyph.top, -glyph.bottom].map(|n| n / 1000.0);
                    (character, (ems[0], ems[1], ems[2]))
                })
                .collect(),
            script: face.constant("scriptPercentScaleDown") / 100.0,
            axis: c("axisHeight"),
            bar: c("fractionRuleThickness"),
            least: [
                (
                    c("fractionNumeratorShiftUp"),
                    c("fractionDenominatorShiftDown"),
                    c("fractionNumeratorGapMin"),
                ),
                (
                    c("fractionNumeratorDisplayStyleShiftUp"),
                    c("fractionDenominatorDisplayStyleShiftDown"),
                    c("fractionNumDisplayStyleGapMin"),
                ),
            ],
        }
    }

    /// Times', which has no such table: the metrics the standard 14 are
    /// published with, and what 5.1 and `css-fonts` make of them. The axis is
    /// at half the height of the `x`, the bar is as thick as an underline, the
    /// gaps are one bar and three, no shift is asked for, and a script is 0.71
    /// of its base.
    fn of_times() -> Numbers {
        Numbers {
            glyphs: BTreeMap::from([
                ('1', (0.5, 0.676, 0.0)),
                ('2', (0.5, 0.676, 0.0)),
                ('3', (0.5, 0.676, 0.014)),
                ('+', (0.564, 0.506, 0.0)),
            ]),
            script: 0.71,
            axis: 0.45 / 2.0,
            bar: 0.05,
            least: [(0.0, 0.0, 0.05), (0.0, 0.0, 0.15)],
        }
    }

    /// `½ + 3` at a size, where a pixel is `pixel` long.
    fn half_and_three(&self, displayed: bool, size: f64, pixel: f64) -> Drawing {
        let (up, down, gap) = self.least[usize::from(displayed)];
        let part = if displayed { size } else { size * self.script };
        let (one, two) = (self.glyphs[&'1'], self.glyphs[&'2']);
        let (axis, bar) = (self.axis * size, self.bar * size);
        // 3.3.2.1, with a pixel of padding on either side.
        let up = f64::max(up * size, axis + bar / 2.0 + gap * size + one.2 * part);
        let down = f64::max(down * size, bar / 2.0 + gap * size + two.1 * part - axis);
        let wide = f64::max(one.0, two.0) * part;
        let centred = |glyph: (f64, f64, f64)| pixel + (wide - glyph.0 * part) / 2.0;
        // The dictionary's four eighteenths of an em round a plus.
        let plus = wide + 2.0 * pixel + size * 4.0 / 18.0;
        let three = plus + self.glyphs[&'+'].0 * size + size * 4.0 / 18.0;
        let glyphs = vec![
            ('1', centred(one), up, part),
            ('2', centred(two), -down, part),
            ('+', plus, 0.0, size),
            ('3', three, 0.0, size),
        ];
        Drawing {
            glyphs,
            bar: [pixel, pixel + wide, axis - bar / 2.0, axis + bar / 2.0],
            width: three + self.glyphs[&'3'].0 * size,
        }
    }
}

/// A book of one chapter, whose markup from its style sheet to the end of its
/// body is `chapter`, that declares its mathematics and brings the face.
fn book_of(face: &MathFace, chapter: &str) -> Vec<u8> {
    let chapter = format!(
        "<html xmlns=\"http://www.w3.org/1999/xhtml\" xml:lang=\"en\"><head><title>t</title>\
         {chapter}</body></html>"
    );
    let package = "<package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" \
                   unique-identifier=\"i\"><metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\
                   <dc:identifier id=\"i\">i</dc:identifier><dc:title>t</dc:title>\
                   <dc:language>en</dc:language></metadata><manifest>\
                   <item id=\"c\" href=\"c.xhtml\" media-type=\"application/xhtml+xml\" \
                   properties=\"mathml\"/>\
                   <item id=\"f\" href=\"math.ttf\" media-type=\"font/ttf\"/></manifest>\
                   <spine><itemref idref=\"c\"/></spine></package>";
    let container = "<container version=\"1.0\" \
                     xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\"><rootfiles>\
                     <rootfile full-path=\"p.opf\" \
                     media-type=\"application/oebps-package+xml\"/></rootfiles></container>";
    let entries = [
        OcfEntry::stored("mimetype", b"application/epub+zip"),
        OcfEntry::deflated("META-INF/container.xml", container.as_bytes()),
        OcfEntry::deflated("p.opf", package.as_bytes()),
        OcfEntry::deflated("c.xhtml", chapter.as_bytes()),
        OcfEntry::deflated("math.ttf", &face.sfnt),
    ];
    ocf_zip(&entries, &[0, 1, 2, 3, 4])
}

/// A formula in a sentence and one displayed, in a book, in a loose HTML file
/// and in a Markdown one: each character and each bar is where the numbers of
/// the face put it, from where the words before it end or from the middle of
/// the page, and nothing is said to be left out.
#[cfg(all(feature = "epub", feature = "markdown"))]
#[test]
fn a_book_an_html_file_and_a_markdown_file_draw_their_formulas() {
    let face = MathFace::committed();
    const NAMESPACE: &str = "xmlns=\"http://www.w3.org/1998/Math/MathML\"";
    let inside = "<mfrac><mn>1</mn><mn>2</mn></mfrac><mo>+</mo><mn>3</mn>";
    let sheet = |url: &str| {
        format!("@font-face {{ font-family: Face; src: url({url}) }} math {{ font-family: Face }}")
    };
    let options = OpenOptions::default();

    let html = format!(
        "<!DOCTYPE html><html lang=en><title>t</title><style>{}</style>\
         <p>Half <math>{inside}</math> in all.</p><math display=block>{inside}</math>",
        sheet(&data_url(&face.sfnt))
    );
    let book = book_of(
        &face,
        &format!(
            "<style>{}</style></head><body><p>Half <math {NAMESPACE}>{inside}</math> in all.</p>\
             <math {NAMESPACE} display=\"block\">{inside}</math>",
            sheet("math.ttf")
        ),
    );
    let markdown = format!(
        "Half <math>{inside}</math> in *all*.\n\n<math display=\"block\">\n{inside}\n</math>\n"
    );

    // Markdown states no face, so what it is set in is the build's.
    let carried = if cfg!(feature = "fallback-math") {
        Numbers::of(&face)
    } else {
        Numbers::of_times()
    };
    // The HTML is written as HTML, which its report says of it.
    let html_is_html = ArchiveWarning::Markup {
        item: String::new(),
        defect: xhtml::MarkupDefect::NotXml,
    };
    let documents = [
        ("a book", Document::open(book), Numbers::of(&face), vec![]),
        (
            "an HTML file",
            Document::open(html.into_bytes()),
            Numbers::of(&face),
            vec![html_is_html],
        ),
        (
            "a Markdown file",
            Document::open_markdown(markdown.into_bytes(), &options),
            carried,
            vec![],
        ),
    ];
    for (name, document, numbers, said) in documents {
        let document = synthesised(name, document.expect(name));
        let warnings = document.archive().expect("a report").warnings();
        assert_eq!(warnings, said, "{name}");
        assert_eq!(document.page_count(), 1, "{name}");
        let page = document.page(0).expect("a page");
        let text = page.text();
        let characters: Vec<_> = text
            .blocks()
            .iter()
            .flat_map(|block| &block.lines)
            .flat_map(|line| &line.chars)
            .collect();
        let shown = page.vector_data(&VectorOptions::default());
        let mut bars: Vec<_> = shown
            .items
            .iter()
            .filter(|item| item.kind == ItemKind::Fill)
            .map(|item| item.bbox.expect("a box"))
            .collect();
        bars.sort_by(|a, b| b.1.total_cmp(&a.1));
        assert_eq!(bars.len(), 2, "{name}: {bars:?}");

        // Three quarters of a point to a pixel, and the text's own size.
        let (size, pixel) = (options.font_size, 0.75);
        for (displayed, found) in [false, true].into_iter().zip(bars) {
            let what = format!("{name}, displayed {displayed}");
            let Drawing { glyphs, bar, width } = numbers.half_and_three(displayed, size, pixel);
            // The one of each character that is in this formula: higher up the
            // page for the one in the sentence.
            let of = |wanted: char| {
                let mut found: Vec<_> = characters
                    .iter()
                    .filter(|c| c.text.chars().eq([wanted]))
                    .collect();
                found.sort_by(|a, b| b.origin.1.total_cmp(&a.origin.1));
                assert_eq!(found.len(), 2, "{what}: {wanted}");
                *found[usize::from(displayed)]
            };
            let (left, baseline) = if displayed {
                (options.page.0 / 2.0 - width / 2.0, of('+').origin.1)
            } else {
                // From the space after the words before it, which is a quarter
                // of an em in Times.
                let last = characters.iter().find(|c| c.text == "f").expect("an f");
                (last.origin.0 + (0.333 + 0.25) * size, last.origin.1)
            };
            let near = |a: f64, b: f64| (a - b).abs() < 2e-3;
            for (character, x, up, size) in glyphs {
                let found = of(character);
                assert!(
                    near(found.origin.0, left + x)
                        && near(found.origin.1, baseline + up)
                        && near(found.size, size),
                    "{what}: {character} is at {:?}, {} large, and not at {:?}, {size}",
                    found.origin,
                    found.size,
                    (left + x, baseline + up)
                );
            }
            let expected = [
                left + bar[0],
                baseline + bar[2],
                left + bar[1],
                baseline + bar[3],
            ];
            let found = [found.0, found.1, found.2, found.3];
            assert!(
                found.iter().zip(expected).all(|(a, b)| near(*a, b)),
                "{what}: the bar is {found:?} and not {expected:?}"
            );
        }
    }
}

/// ISO 32000-2 14.8.6.3: every notation MathML has, in a book, an HTML file and
/// a Markdown one, is a `/Formula` whose elements are the source's, each in the
/// MathML namespace with its attributes and its characters; the document is
/// held to the structure rules as they stand, and declares what it uses.
#[cfg(all(feature = "epub", feature = "markdown"))]
#[test]
fn formulas_carry_their_mathml_in_the_structure() {
    let face = MathFace::committed();
    // Each `math`'s attributes and what is in it, and what it reads back as
    // where a style hides something of it.
    let sources: [(&str, &str, Option<&str>); 10] = [
        (
            " alttext=\"x plus three halves\" display=\"block\"",
            "<mi mathvariant=\"normal\">x</mi><mo form=\"infix\">+</mo>\
             <mfrac linethickness=\"2px\"><mn>3</mn><mn>2</mn></mfrac>",
            None,
        ),
        // What is drawn is an italic letter and a minus, and what is said is
        // what is written; and an operator nothing draws is an operator.
        (
            "",
            "<mi>sin</mi><mo>\u{2061}</mo><mrow><mo>-</mo><mi>x</mi></mrow>\
             <mspace width=\"1em\"/><mtext>if</mtext><ms lquote=\"&lt;\">s</ms>",
            None,
        ),
        (
            "",
            "<msqrt><mi>a</mi><mo>+</mo><mn>1</mn></msqrt>\
             <mroot><mfrac><mn>1</mn><mi>b</mi></mfrac><mn>3</mn></mroot>",
            None,
        ),
        (
            "",
            "<msup><mi>x</mi><mn>2</mn></msup><msub><mi>x</mi><mi>i</mi></msub>\
             <msubsup><mi>x</mi><mi>i</mi><mn>2</mn></msubsup>\
             <mmultiscripts><mi>C</mi><mrow/><mn>2</mn><mprescripts/><mn>6</mn><mn>14</mn>\
             </mmultiscripts>",
            None,
        ),
        (
            " displaystyle=\"true\"",
            "<munderover><mo>\u{2211}</mo><mrow><mi>i</mi><mo>=</mo><mn>0</mn></mrow><mi>n</mi>\
             </munderover><mover accent=\"true\"><mi>v</mi><mo>\u{2192}</mo></mover>\
             <munder><mi>lim</mi><mi>n</mi></munder>",
            None,
        ),
        (
            "",
            "<mrow><mo>(</mo><mtable columnalign=\"left right\">\
             <mtr><mtd columnspan=\"2\"><mi>a</mi></mtd></mtr>\
             <mtr rowalign=\"bottom\"><mtd><mn>1</mn></mtd>\
             <mtd><mfrac><mn>1</mn><mn>2</mn></mfrac></mtd></mtr></mtable><mo>)</mo></mrow>",
            None,
        ),
        (
            "",
            "<mstyle mathcolor=\"#ff0000\"><mi>a</mi></mstyle><mpadded width=\"+1em\"><mi>b</mi>\
             </mpadded><merror><mi>c</mi></merror><menclose notation=\"circle\"><mi>d</mi>\
             </menclose><mfenced open=\"[\" separators=\";\"><mi>e</mi><mi>f</mi></mfenced>",
            None,
        ),
        // The page has nothing of a phantom, and its place is kept.
        (
            "",
            "<mi>a</mi><mphantom><mi>b</mi></mphantom>",
            Some("<mi>a</mi><mphantom><mi/></mphantom>"),
        ),
        // The page has the first of these, and nothing of the others.
        (
            "",
            "<semantics><mi>a</mi><annotation encoding=\"application/x-tex\">a</annotation>\
             </semantics><maction actiontype=\"toggle\"><mi>b</mi><mi>c</mi></maction>",
            Some(
                "<semantics><mi>a</mi></semantics>\
                 <maction actiontype=\"toggle\"><mi>b</mi></maction>",
            ),
        ),
        // What only a page has a use for, and what is not MathML's.
        (
            " id=\"f\" class=\"c\"",
            "<mi style=\"color: red\">a</mi><mtext>so <em>on</em></mtext>",
            Some("<mi>a</mi><mtext>so <!em>on</!em></mtext>"),
        ),
    ];
    let namespace = "xmlns=\"http://www.w3.org/1998/Math/MathML\"";
    let html_namespace = "<em xmlns=\"http://www.w3.org/1999/xhtml\">";
    let paragraphs = |namespace: &str| -> String {
        sources
            .iter()
            .map(|(attributes, inside, _)| {
                format!("<p>So <math {namespace}{attributes}>{inside}</math> is.</p>")
            })
            .collect()
    };
    let sheet = |url: &str| {
        format!("@font-face {{ font-family: Face; src: url({url}) }} math {{ font-family: Face }}")
    };
    let html = format!(
        "<!DOCTYPE html><html lang=\"en\"><title>t</title><style>{}</style>{}",
        sheet(&data_url(&face.sfnt)),
        paragraphs("")
    );
    let book = book_of(
        &face,
        &format!(
            "<style>{}</style></head><body>{}",
            sheet("math.ttf"),
            paragraphs(namespace).replace("<em>", html_namespace)
        ),
    );
    let markdown: String = sources
        .iter()
        .map(|(attributes, inside, _)| format!("So <math{attributes}>{inside}</math> is.\n\n"))
        .collect();
    let documents = [
        ("a book", Document::open(book)),
        ("an HTML file", Document::open(html.into_bytes())),
        (
            "a Markdown file",
            Document::open_markdown(markdown.into_bytes(), &OpenOptions::default()),
        ),
    ];
    for (name, document) in documents {
        let document = synthesised(name, document.expect(name));
        assert_eq!(document.pdf_version(), "PDF 2.0", "{name}");
        assert_eq!(
            document.extensions(),
            [DeveloperExtension::namespace_inclusion()],
            "{name}"
        );
        let findings = document
            .validate_pdfua_with(PdfUaCoverage::STRUCTURE)
            .findings;
        // Markdown has no way to say a language, which is a finding of its own.
        let language = name == "a Markdown file";
        assert_eq!(
            findings.len(),
            usize::from(language),
            "{name}: {findings:?}"
        );

        let archived = document.validate_pdfa_with(PdfACoverage::STRUCTURE);
        assert!(archived.findings.is_empty(), "{name}: {archived:?}");
        let found = formulas(&document);
        assert_eq!(found.len(), sources.len(), "{name}");
        for (formula, (attributes, inside, read)) in found.iter().zip(sources) {
            let attributes = attributes.replace(" id=\"f\" class=\"c\"", "");
            let expected = format!("<math{attributes}>{}</math>", read.unwrap_or(inside));
            assert_eq!(markup(&document, formula), expected, "{name}");
            let alternative = formula.alt.as_deref().expect("a description");
            assert!(!alternative.is_empty(), "{name}: {expected}");
        }
        assert_eq!(found[0].alt.as_deref(), Some("x plus three halves"));
        assert_eq!(
            found[2].alt.as_deref(),
            Some("\u{221A}(a + 1)\u{221A}[3](1/b)")
        );

        // The signs of the radicals and the fences `mfenced` states are what
        // draws those elements, and nobody else's.
        let mut signs = Vec::new();
        let mut open: Vec<&StructKid> = found.iter().flat_map(|formula| &formula.kids).collect();
        while let Some(kid) = open.pop() {
            let StructKid::Element(element) = kid else {
                continue;
            };
            open.extend(&element.kids);
            let own: String = element
                .kids
                .iter()
                .map(|kid| drawn(&document, kid))
                .collect();
            if !own.is_empty() && !["mi", "mn", "mo", "mtext", "ms"].contains(&&*element.raw_type) {
                signs.push((element.raw_type.clone(), own));
            }
        }
        signs.sort();
        let expected = [
            ("em", "on"),
            ("mfenced", "[;)"),
            ("mroot", "\u{221A}"),
            ("msqrt", "\u{221A}"),
        ];
        let expected = expected.map(|(element, own)| (element.to_owned(), own.to_owned()));
        assert_eq!(signs, expected, "{name}");
    }
}
