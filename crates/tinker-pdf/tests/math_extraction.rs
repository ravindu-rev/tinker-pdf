//! Mathematics read off a page (`docs/design/math-extraction.md`): formulas
//! this engine lays out from known MathML, read back with the structure that
//! states them hidden.
//!
//! What a page holds is known from the markup it was laid out from: the
//! characters of a formula are those its `/Formula` element encloses, and the
//! page is asked for them again by what it draws alone. Nothing here is
//! compared with another reader's answer (ruling 13).

mod mathml_support;
mod written_support;

use std::collections::BTreeSet;

use mathml_support::face::{data_url, MathFace};
use tinker_pdf::math::{MathOptions, MathSource, MathWarning, MathZone, MAX_MATH_GLYPHS};
use tinker_pdf::{
    Document, DocumentBuilder, FromHtml as _, PageBox, StructElement, StructKid, TextPage,
    TextPosition,
};

/// A formula the tests lay out and read: what stands in its `math` element.
struct Formula {
    mathml: &'static str,
}

const fn formula(mathml: &'static str) -> Formula {
    Formula { mathml }
}

/// Scripts, of scripts, three deep, before their base and after it.
const SCRIPTS: [Formula; 17] = [
    formula("<msup><mi>x</mi><mn>2</mn></msup>"),
    formula(
        "<msub><mi>a</mi><mn>1</mn></msub><mo>+</mo><msub><mi>a</mi><mn>2</mn></msub><mo>+</mo>\
         <mi>⋯</mi><mo>+</mo><msub><mi>a</mi><mi>n</mi></msub>",
    ),
    formula(
        "<msubsup><mi>x</mi><mi>i</mi><mn>2</mn></msubsup><mo>−</mo>\
         <msubsup><mi>y</mi><mrow><mi>j</mi><mi>k</mi></mrow>\
         <mrow><mi>n</mi><mo>+</mo><mn>1</mn></mrow></msubsup>",
    ),
    formula(
        "<msup><mi>e</mi><mrow><mo>−</mo><msup><mi>x</mi><mn>2</mn></msup></mrow></msup>",
    ),
    formula(
        "<msup><mi>x</mi><msup><mi>y</mi><msup><mi>z</mi><mi>w</mi></msup></msup></msup>\
         <mo>=</mo><mn>1</mn>",
    ),
    formula(
        "<msub><mi>x</mi><msub><mi>i</mi><msub><mi>j</mi><mi>k</mi></msub></msub></msub>\
         <mo>≤</mo><mi>y</mi>",
    ),
    formula(
        "<msup><mi>x</mi><msub><mi>n</mi><mi>k</mi></msub></msup><mo>+</mo>\
         <msub><mi>y</mi><msup><mi>m</mi><mn>2</mn></msup></msub>",
    ),
    formula(
        "<msubsup><mi>x</mi><msub><mi>i</mi><mi>j</mi></msub><msup><mi>k</mi><mi>l</mi></msup>\
         </msubsup><mo>∈</mo><msup><mi>ℝ</mi><mi>n</mi></msup>",
    ),
    formula(
        "<msup><mrow><mo>(</mo><mi>x</mi><mo>+</mo><mn>1</mn><mo>)</mo></mrow><mi>n</mi></msup>",
    ),
    formula(
        "<msup><mi>f</mi><mo>′</mo></msup><mo>(</mo><mi>x</mi><mo>)</mo><mo>=</mo>\
         <mn>2</mn><mi>x</mi>",
    ),
    formula(
        "<mmultiscripts><mi>C</mi><mi>k</mi><none/><mprescripts/><mi>n</mi><none/>\
         </mmultiscripts>",
    ),
    formula(
        "<mmultiscripts><mi>X</mi><mi>a</mi><mi>b</mi><mprescripts/><mi>c</mi><mi>d</mi>\
         </mmultiscripts><mo>→</mo><mi>Y</mi>",
    ),
    formula(
        "<mmultiscripts><mi>U</mi><mprescripts/><mn>92</mn><mn>238</mn></mmultiscripts>",
    ),
    formula(
        "<msup><mi>sin</mi><mn>2</mn></msup><mi>θ</mi><mo>+</mo>\
         <msup><mi>cos</mi><mn>2</mn></msup><mi>θ</mi><mo>=</mo><mn>1</mn>",
    ),
    formula(
        "<msup><mi>x</mi><mn>2</mn></msup><msup><mi>y</mi><mn>3</mn></msup><mi>z</mi>",
    ),
    formula(
        "<msub><mi>log</mi><mn>2</mn></msub><mi>n</mi><mo>&lt;</mo><msub><mi>ℵ</mi><mn>0</mn></msub>",
    ),
    formula(
        "<msup><mi>x</mi><mrow><mn>2</mn><mo>(</mo><mi>n</mi><mo>−</mo><mn>1</mn><mo>)</mo></mrow>\
         </msup><mo>⋅</mo><mn>3.14</mn>",
    ),
];

/// Fractions, radicals and large operators, in one another.
const STACKED: [Formula; 22] = [
    formula(
        "<mi>x</mi><mo>=</mo><mfrac><mrow><mo>−</mo><mi>b</mi><mo>±</mo><msqrt>\
         <msup><mi>b</mi><mn>2</mn></msup><mo>−</mo><mn>4</mn><mi>a</mi><mi>c</mi></msqrt></mrow>\
         <mrow><mn>2</mn><mi>a</mi></mrow></mfrac>",
    ),
    formula(
        "<munderover><mo>∑</mo><mrow><mi>i</mi><mo>=</mo><mn>1</mn></mrow><mi>n</mi></munderover>\
         <mi>i</mi><mo>=</mo><mfrac><mrow><mi>n</mi><mo>(</mo><mi>n</mi><mo>+</mo><mn>1</mn>\
         <mo>)</mo></mrow><mn>2</mn></mfrac>",
    ),
    formula(
        "<msubsup><mo>∫</mo><mn>0</mn><mi>∞</mi></msubsup>\
         <msup><mi>e</mi><mrow><mo>−</mo><msup><mi>x</mi><mn>2</mn></msup></mrow></msup>\
         <mi>d</mi><mi>x</mi><mo>=</mo><mfrac><msqrt><mi>π</mi></msqrt><mn>2</mn></mfrac>",
    ),
    formula(
        "<mfrac><mn>1</mn><mrow><mi>σ</mi><msqrt><mn>2</mn><mi>π</mi></msqrt></mrow></mfrac>\
         <msup><mi>e</mi><mrow><mo>−</mo><mfrac><mn>1</mn><mn>2</mn></mfrac>\
         <msup><mi>z</mi><mn>2</mn></msup></mrow></msup>",
    ),
    formula(
        "<mroot><mi>x</mi><mn>3</mn></mroot><mo>+</mo><msqrt><mfrac><mi>a</mi><mi>b</mi></mfrac>\
         </msqrt><mo>≤</mo><mn>3</mn>",
    ),
    formula(
        "<mfrac><mn>1</mn><mrow><mn>1</mn><mo>+</mo><mfrac><mn>1</mn><mrow><mn>1</mn><mo>+</mo>\
         <mfrac><mn>1</mn><mi>x</mi></mfrac></mrow></mfrac></mrow></mfrac>",
    ),
    formula(
        "<msqrt><mi>x</mi><mo>+</mo><msqrt><mi>y</mi><mo>+</mo><msqrt><mi>z</mi></msqrt></msqrt>\
         </msqrt>",
    ),
    formula(
        "<munderover><mo>∏</mo><mrow><mi>k</mi><mo>=</mo><mn>1</mn></mrow><mi>∞</mi></munderover>\
         <mfrac><mrow><mn>1</mn><mo>−</mo><msup><mi>q</mi><mrow><mn>2</mn><mi>k</mi></mrow></msup>\
         </mrow><mrow><mn>1</mn><mo>−</mo><msup><mi>q</mi><mi>k</mi></msup></mrow></mfrac>",
    ),
    formula(
        "<mover accent=\"true\"><mi>x</mi><mo>¯</mo></mover><mo>=</mo>\
         <mfrac><mn>1</mn><mi>n</mi></mfrac>\
         <munderover><mo>∑</mo><mrow><mi>i</mi><mo>=</mo><mn>1</mn></mrow><mi>n</mi></munderover>\
         <msub><mi>x</mi><mi>i</mi></msub>",
    ),
    formula(
        "<mfrac><mrow><mi>∂</mi><mi>u</mi></mrow><mrow><mi>∂</mi><mi>t</mi></mrow></mfrac><mo>=</mo>\
         <mi>k</mi><mfrac><mrow><msup><mi>∂</mi><mn>2</mn></msup><mi>u</mi></mrow>\
         <mrow><mi>∂</mi><msup><mi>x</mi><mn>2</mn></msup></mrow></mfrac>",
    ),
    formula(
        "<mo>∮</mo><mi>E</mi><mo>⋅</mo><mi>d</mi><mi>A</mi><mo>=</mo>\
         <mfrac><mi>Q</mi><msub><mi>ε</mi><mn>0</mn></msub></mfrac>",
    ),
    formula(
        "<munder><mo>∑</mo><mrow><mn>1</mn><mo>≤</mo><mi>i</mi><mo>&lt;</mo><mi>j</mi><mo>≤</mo>\
         <mi>n</mi></mrow></munder><msub><mi>x</mi><mrow><mi>i</mi><mi>j</mi></mrow></msub>",
    ),
    formula(
        "<mover><mrow><mi>a</mi><mo>+</mo><mi>b</mi></mrow><mo>⏞</mo></mover><mo>=</mo>\
         <munder><mrow><mi>c</mi><mo>+</mo><mi>d</mi></mrow><mo>⏟</mo></munder>",
    ),
    formula(
        "<mover accent=\"true\"><mi>v</mi><mo>→</mo></mover><mo>⋅</mo>\
         <mover accent=\"true\"><mi>w</mi><mo>^</mo></mover>",
    ),
    formula(
        "<msup><mi>x</mi><mfrac><mn>1</mn><mn>2</mn></mfrac></msup><mo>≠</mo>\
         <msup><mi>x</mi><mrow><mi>n</mi><mo>/</mo><mn>2</mn></mrow></msup>",
    ),
    formula(
        "<mfrac><mfrac><mi>a</mi><mi>b</mi></mfrac><mfrac><mi>c</mi><mi>d</mi></mfrac></mfrac>\
         <mo>=</mo><mfrac><mrow><mi>a</mi><mi>d</mi></mrow><mrow><mi>b</mi><mi>c</mi></mrow></mfrac>",
    ),
    formula(
        "<munderover><mo>∑</mo><mrow><mi>i</mi><mo>=</mo><mn>1</mn></mrow><mi>m</mi></munderover>\
         <munderover><mo>∑</mo><mrow><mi>j</mi><mo>=</mo><mn>1</mn></mrow><mi>n</mi></munderover>\
         <msub><mi>a</mi><mrow><mi>i</mi><mi>j</mi></mrow></msub>",
    ),
    formula("<mi>X</mi><mover><mo>→</mo><mi>f</mi></mover><mi>Y</mi>"),
    formula(
        "<munder><mi>max</mi><mrow><mi>x</mi><mo>∈</mo><mi>A</mi></mrow></munder>\
         <mi>f</mi><mo>(</mo><mi>x</mi><mo>)</mo>",
    ),
    formula(
        "<mfrac><mrow><mi>d</mi><mi>y</mi></mrow><mrow><mi>d</mi><mi>x</mi></mrow></mfrac>\
         <mo>=</mo><mi>lim</mi><mfrac><mrow><mi>Δ</mi><mi>y</mi></mrow>\
         <mrow><mi>Δ</mi><mi>x</mi></mrow></mfrac>",
    ),
    formula(
        "<mfrac><mrow><msubsup><mo>∑</mo><mrow><mi>i</mi><mo>=</mo><mn>1</mn></mrow><mi>n</mi>\
         </msubsup><msub><mi>x</mi><mi>i</mi></msub></mrow><mi>n</mi></mfrac>",
    ),
    formula(
        "<munder><mi>lim</mi><mrow><mi>n</mi><mo>→</mo><mi>∞</mi></mrow></munder>\
         <msqrt><mfrac><mrow><mi>n</mi><mo>+</mo><mn>1</mn></mrow><mi>n</mi></mfrac></msqrt>\
         <mo>=</mo><mn>1</mn>",
    ),
];

/// Matrices, cases, and what stands between tall delimiters.
const GRIDS: [Formula; 18] = [
    formula(
        "<mi>A</mi><mo>=</mo><mrow><mo>(</mo><mtable><mtr><mtd><mi>a</mi></mtd>\
         <mtd><mi>b</mi></mtd></mtr><mtr><mtd><mi>c</mi></mtd><mtd><mi>d</mi></mtd></mtr></mtable>\
         <mo>)</mo></mrow>",
    ),
    formula(
        "<mi>det</mi><mrow><mo>|</mo><mtable><mtr><mtd><mi>a</mi></mtd><mtd><mi>b</mi></mtd></mtr>\
         <mtr><mtd><mi>c</mi></mtd><mtd><mi>d</mi></mtd></mtr></mtable><mo>|</mo></mrow><mo>=</mo>\
         <mi>a</mi><mi>d</mi><mo>−</mo><mi>b</mi><mi>c</mi>",
    ),
    formula(
        "<mrow><mo>|</mo><mi>x</mi><mo>|</mo></mrow><mo>=</mo><mrow><mo>{</mo><mtable>\
         <mtr><mtd><mi>x</mi></mtd><mtd><mi>x</mi><mo>≥</mo><mn>0</mn></mtd></mtr>\
         <mtr><mtd><mo>−</mo><mi>x</mi></mtd><mtd><mi>x</mi><mo>&lt;</mo><mn>0</mn></mtd></mtr>\
         </mtable></mrow>",
    ),
    formula(
        "<mrow><mo>[</mo><mtable><mtr><mtd><mn>1</mn></mtd><mtd><mn>0</mn></mtd>\
         <mtd><mn>0</mn></mtd></mtr><mtr><mtd><mn>0</mn></mtd><mtd><mn>1</mn></mtd>\
         <mtd><mn>0</mn></mtd></mtr><mtr><mtd><mn>0</mn></mtd><mtd><mn>0</mn></mtd>\
         <mtd><mn>1</mn></mtd></mtr></mtable><mo>]</mo></mrow><mi>v</mi><mo>=</mo><mi>v</mi>",
    ),
    formula(
        "<mi>v</mi><mo>=</mo><mrow><mo>(</mo><mtable><mtr><mtd><mi>x</mi></mtd></mtr>\
         <mtr><mtd><mi>y</mi></mtd></mtr><mtr><mtd><mi>z</mi></mtd></mtr></mtable><mo>)</mo></mrow>",
    ),
    formula(
        "<msup><mrow><mo>(</mo><mfrac><mi>a</mi><mi>b</mi></mfrac><mo>)</mo></mrow><mn>2</mn></msup>\
         <mo>=</mo><mfrac><msup><mi>a</mi><mn>2</mn></msup><msup><mi>b</mi><mn>2</mn></msup></mfrac>",
    ),
    formula(
        "<mrow><mo>⌊</mo><mfrac><mi>n</mi><mn>2</mn></mfrac><mo>⌋</mo></mrow><mo>+</mo>\
         <mrow><mo>⌈</mo><mfrac><mi>n</mi><mn>2</mn></mfrac><mo>⌉</mo></mrow><mo>=</mo><mi>n</mi>",
    ),
    formula(
        "<mrow><mo>(</mo><mfrac linethickness=\"0\"><mi>n</mi><mi>k</mi></mfrac><mo>)</mo></mrow>\
         <mo>=</mo><mfrac><mrow><mi>n</mi><mo>!</mo></mrow><mrow><mi>k</mi><mo>!</mo><mo>(</mo>\
         <mi>n</mi><mo>−</mo><mi>k</mi><mo>)</mo><mo>!</mo></mrow></mfrac>",
    ),
    formula(
        "<mrow><mo>[</mo><mtable><mtr><mtd><mrow><mo>(</mo><mtable><mtr><mtd><mi>a</mi></mtd>\
         <mtd><mi>b</mi></mtd></mtr><mtr><mtd><mi>c</mi></mtd><mtd><mi>d</mi></mtd></mtr></mtable>\
         <mo>)</mo></mrow></mtd><mtd><mi>u</mi></mtd></mtr><mtr><mtd><mi>w</mi></mtd>\
         <mtd><mn>1</mn></mtd></mtr></mtable><mo>]</mo></mrow>",
    ),
    formula(
        "<mrow><mo>(</mo><mtable><mtr><mtd><mfrac><mn>1</mn><mn>2</mn></mfrac></mtd>\
         <mtd><msup><mi>x</mi><mn>2</mn></msup></mtd></mtr><mtr><mtd><msqrt><mi>y</mi></msqrt></mtd>\
         <mtd><msub><mi>z</mi><mi>i</mi></msub></mtd></mtr></mtable><mo>)</mo></mrow>",
    ),
    formula(
        "<mrow><mo>[</mo><mtable><mtr><mtd><mi>a</mi></mtd><mtd><mi>b</mi></mtd></mtr>\
         <mtr><mtd></mtd><mtd><mi>c</mi></mtd></mtr></mtable><mo>]</mo></mrow>",
    ),
    formula(
        "<munder><mi>lim</mi><mrow><mi>n</mi><mo>→</mo><mi>∞</mi></mrow></munder>\
         <msup><mrow><mo>(</mo><mn>1</mn><mo>+</mo><mfrac><mn>1</mn><mi>n</mi></mfrac><mo>)</mo>\
         </mrow><mi>n</mi></msup><mo>=</mo><mi>e</mi>",
    ),
    formula(
        "<msup><mi>e</mi><mrow><mo>−</mo><msup><mrow><mo>(</mo><mfrac><mrow><mi>x</mi><mo>−</mo>\
         <mi>μ</mi></mrow><mi>σ</mi></mfrac><mo>)</mo></mrow><mn>2</mn></msup></mrow></msup>",
    ),
    formula(
        "<mrow><mo>‖</mo><mi>x</mi><mo>‖</mo></mrow><mo>=</mo>\
         <msqrt><mrow><mo>⟨</mo><mi>x</mi><mo>,</mo><mi>x</mi><mo>⟩</mo></mrow></msqrt>",
    ),
    formula(
        "<mi>P</mi><mrow><mo>(</mo><mi>A</mi><mo>|</mo><mi>B</mi><mo>)</mo></mrow><mo>=</mo>\
         <mfrac><mrow><mi>P</mi><mo>(</mo><mi>B</mi><mo>|</mo><mi>A</mi><mo>)</mo><mi>P</mi>\
         <mo>(</mo><mi>A</mi><mo>)</mo></mrow><mrow><mi>P</mi><mo>(</mo><mi>B</mi><mo>)</mo></mrow>\
         </mfrac>",
    ),
    formula(
        "<msub><mi>a</mi><mi>n</mi></msub><mo>=</mo><mrow><mo>{</mo><mtable>\
         <mtr><mtd><mn>1</mn></mtd><mtd><mtext>if odd</mtext></mtd></mtr>\
         <mtr><mtd><mi>n</mi></mtd><mtd><mtext>if even</mtext></mtd></mtr></mtable></mrow>",
    ),
    formula(
        "<mrow><mo>(</mo><mtable><mtr><mtd><msub><mi>a</mi><mn>11</mn></msub></mtd>\
         <mtd><mi>⋯</mi></mtd><mtd><msub><mi>a</mi><mrow><mn>1</mn><mi>n</mi></mrow></msub></mtd>\
         </mtr><mtr><mtd><mi>⋮</mi></mtd><mtd><mi>⋱</mi></mtd><mtd><mi>⋮</mi></mtd></mtr>\
         <mtr><mtd><msub><mi>a</mi><mrow><mi>m</mi><mn>1</mn></mrow></msub></mtd>\
         <mtd><mi>⋯</mi></mtd><mtd><msub><mi>a</mi><mrow><mi>m</mi><mi>n</mi></mrow></msub></mtd>\
         </mtr></mtable><mo>)</mo></mrow>",
    ),
    formula(
        "<mo>{</mo><mi>x</mi><mo>∈</mo><mi>A</mi><mo>|</mo><mi>x</mi><mo>≥</mo><mn>0</mn><mo>}</mo>",
    ),
];

/// Every formula of the file.
fn formulas() -> impl Iterator<Item = &'static Formula> {
    SCRIPTS.iter().chain(&STACKED).chain(&GRIDS)
}

/// A document laid out from `body`, its formulas set in the committed
/// mathematics face where `face` is one and in the faces of the build where
/// it is not.
#[track_caller]
fn laid_out(face: Option<&MathFace>, body: &str) -> Document {
    let style = face.map_or(String::new(), |face| {
        format!(
            "@font-face {{ font-family: Face; src: url({}) }} math {{ font-family: Face }}",
            data_url(&face.sfnt)
        )
    });
    let markup = format!(
        "<!DOCTYPE html><html lang=\"en\"><head><title>t</title><style>{style}</style></head>\
         <body>{body}</body></html>"
    );
    let (builder, _) =
        DocumentBuilder::from_html(&markup, "", PageBox::new(612.0, 792.0)).expect("a document");
    written_support::authored("formulas", builder.finish())
}

/// `formula` in its `math` element.
fn math(formula: &Formula, display: bool) -> String {
    let display = if display { " display=\"block\"" } else { "" };
    format!("<math{display}>{}</math>", formula.mathml)
}

/// The character at `at`, and every character's place, white space aside.
fn places(text: &TextPage) -> impl Iterator<Item = (TextPosition, &tinker_pdf::TextChar)> {
    text.blocks().iter().enumerate().flat_map(|(block, lines)| {
        lines
            .lines
            .iter()
            .enumerate()
            .flat_map(move |(line, chars)| {
                let place = move |(char, c)| (TextPosition { block, line, char }, c);
                chars.chars.iter().enumerate().map(place)
            })
    })
}

/// The characters at `chars`, as they read.
fn read(text: &TextPage, chars: &[TextPosition]) -> String {
    let at = |at: &TextPosition| {
        text.blocks()[at.block].lines[at.line].chars[at.char]
            .text
            .clone()
    };
    chars.iter().map(at).collect()
}

/// The marked-content sequences `kids` enclose on page `index`.
fn sequences(kids: &[StructKid], index: u32, found: &mut BTreeSet<u32>) {
    for kid in kids {
        match kid {
            StructKid::Content { page, mcid, .. } if *page == Some(index) => {
                found.insert(*mcid);
            }
            StructKid::Element(element) => sequences(&element.kids, index, found),
            _ => {}
        }
    }
}

/// Whether the `math` element of a `/Formula` is a displayed one.
fn is_displayed(formula: &StructElement) -> bool {
    formula.kids.iter().any(|kid| match kid {
        StructKid::Element(math) => math
            .namespace_attributes
            .iter()
            .any(|owned| owned.get("display") == Some("block")),
        _ => false,
    })
}

/// The formulas of page `index` as its structure tree has them: whether each
/// is displayed, and its characters.
fn known(document: &Document, index: u32) -> Vec<(bool, Vec<TextPosition>)> {
    let text = document.page(index).expect("a page").text();
    let mut known: Vec<(bool, Vec<TextPosition>)> = mathml_support::formulas(document)
        .iter()
        .map(|formula| {
            let mut own = BTreeSet::new();
            sequences(&formula.kids, index, &mut own);
            let chars = places(&text)
                .filter(|(_, c)| c.mcid.is_some_and(|mcid| own.contains(&mcid)))
                .filter(|(_, c)| !c.text.trim().is_empty())
                .map(|(at, _)| at)
                .collect();
            (is_displayed(formula), chars)
        })
        .filter(|(_, chars): &(bool, Vec<TextPosition>)| !chars.is_empty())
        .collect();
    known.sort_by(|a, b| a.1.cmp(&b.1));
    known
}

/// The zones of page `index`, read from what it draws alone.
fn hidden(document: &Document, index: u32) -> Vec<MathZone> {
    let options = MathOptions {
        hide_structure: true,
    };
    document.page(index).expect("a page").math(&options)
}

/// Holds the zones of every page of `document` to its formulas.
#[track_caller]
fn assert_zones_are_the_formulas(document: &Document) -> usize {
    let mut formulas = 0;
    for index in 0..document.page_count() {
        let text = document.page(index).expect("a page").text();
        let tell = |(display, chars): &(bool, Vec<TextPosition>)| {
            let display = if *display { "displayed" } else { "inline" };
            format!("{display} {}", read(&text, chars))
        };
        let known = known(document, index);
        let zones: Vec<(bool, Vec<TextPosition>)> = hidden(document, index)
            .into_iter()
            .map(|zone| {
                assert_eq!(zone.source, MathSource::Inferred);
                assert_eq!(zone.warnings, []);
                (zone.display, zone.chars)
            })
            .collect();
        let known_text: Vec<String> = known.iter().map(tell).collect();
        let zone_text: Vec<String> = zones.iter().map(tell).collect();
        assert_eq!(zone_text, known_text, "page {index}");
        assert_eq!(zones, known, "page {index}, by their places");
        formulas += known.len();
    }
    formulas
}

/// The glyphs of the Symbol face the drawn pages show, by their names in the
/// face, with their advances (Adobe's metrics of the standard fourteen): the
/// codes `(!)`, `(")` and so on.
const SYMBOLS: [(&str, u16); 12] = [
    ("element", 713),
    ("lessequal", 549),
    ("summation", 713),
    ("radical", 549),
    ("parenlefttp", 384),
    ("parenleftex", 384),
    ("parenleftbt", 384),
    ("parenrighttp", 384),
    ("parenrightex", 384),
    ("parenrightbt", 384),
    ("alpha", 631),
    ("minus", 549),
];

/// A page of the content `content`, 612 by 792 points, with Times-Roman as
/// `/R`, Times-Italic as `/I` and [`SYMBOLS`] as `/S`.
#[track_caller]
fn drawn(content: &str) -> Document {
    let mut builder = DocumentBuilder::new();
    assert!(builder.add_base_font(b"R", b"Times-Roman"));
    assert!(builder.add_base_font(b"I", b"Times-Italic"));
    let (names, widths): (Vec<&str>, Vec<u16>) = SYMBOLS.into_iter().unzip();
    assert!(builder.add_named_font(b"S", b"Symbol", b'!', &names, &widths));
    builder.add_page(612.0, 792.0, |page| page.raw(content.as_bytes()));
    written_support::authored("drawn", builder.finish())
}

/// The zones of [`drawn`]'s page, as they read.
#[track_caller]
fn zones_of(content: &str) -> Vec<String> {
    let document = drawn(content);
    let text = document.page(0).expect("a page").text();
    hidden(&document, 0)
        .iter()
        .map(|zone| read(&text, &zone.chars))
        .collect()
}

/// FT-34.2's exit: every formula this engine lays out is one zone holding its
/// characters and no other, displayed where it stands alone and inline where
/// it stands in a sentence; prose is none; and a zone past the cap is named
/// and not read.
#[test]
fn zones_are_found_on_generated_formulas() {
    let face = MathFace::committed();

    let displayed: String = formulas()
        .map(|formula| format!("<p>Words before it.</p>{}", math(formula, true)))
        .collect();
    let document = laid_out(Some(&face), &displayed);
    assert_eq!(assert_zones_are_the_formulas(&document), formulas().count());

    // In a sentence, before a word and before its punctuation.
    let inline: String = formulas()
        .map(|formula| {
            let math = math(formula, false);
            format!("<p>The value of {math} is given. Let it be {math}, and go on.</p>")
        })
        .collect();
    let document = laid_out(Some(&face), &inline);
    assert_eq!(
        assert_zones_are_the_formulas(&document),
        2 * formulas().count()
    );

    // Prose, with what a sentence borrows from mathematics.
    let prose = "<h1>1. Of x and y</h1>\
        <p>A note<sup>1</sup> and another<sup>2, 3</sup>; the 2<sup>nd</sup> of H<sub>2</sub>O.</p>\
        <p>It is −5 °C, or 23 °F ± 2, at a price of $4.50 (50% off) – see §3.2, p. 12…</p>\
        <p>“Quoted,” said ‘he’ — e.g. a/b, and/or, C++, #1 &amp; #2, 5′10″, ½ cup, 3 × 4 cm.</p>\
        <ul><li>One</li><li>Two [sic]</li></ul>\
        <p>x = 1 + 2</p><p>f(x) = 2x, i.e. {x | x &gt; 0} and a &lt; b.</p>\
        <table border=\"1\"><tr><td>1</td><td>2</td></tr><tr><td>3</td><td>4</td></tr></table>\
        <p>1 Notes at the foot † and ‡, 2020–2021, №&nbsp;5, © 2020, €10.</p>";
    let document = laid_out(None, prose);
    for index in 0..document.page_count() {
        let page = document.page(index).expect("a page");
        for hide_structure in [false, true] {
            let zones = page.math(&MathOptions { hide_structure });
            let text = page.text();
            let zones: Vec<String> = zones.iter().map(|zone| read(&text, &zone.chars)).collect();
            assert_eq!(zones, Vec::<String>::new());
        }
    }

    // A row of `x∈` as long as the cap, and one glyph longer: the zone past
    // it is named with its glyphs, and nothing of it is dropped.
    for glyphs in [MAX_MATH_GLYPHS, MAX_MATH_GLYPHS + 1] {
        let mut content = String::from("BT 1 0 0 1 10 400 Tm ");
        for at in 0..glyphs {
            // Both faces at a size that sets the whole of the row on the page.
            content += if at % 2 == 0 {
                "/I 0.2 Tf (x) Tj "
            } else {
                "/S 0.2 Tf (!) Tj "
            };
        }
        content += "ET";
        let zones = hidden(&drawn(&content), 0);
        let refused = [MathWarning::ZoneTooLarge { glyphs }];
        let warned: &[MathWarning] = if glyphs > MAX_MATH_GLYPHS {
            &refused
        } else {
            &[]
        };
        assert_eq!(zones.len(), 1);
        assert_eq!(zones[0].chars.len(), glyphs);
        assert_eq!(zones[0].warnings, warned);
    }
}

/// A formula drawn up the page is read as it stands: its zone holds its
/// characters and nothing of the line it crosses, and its box is where they
/// are on the page.
#[test]
fn a_formula_turned_a_quarter_is_read() {
    let content = "BT /R 12 Tf 1 0 0 1 72 400 Tm (Words along the page) Tj ET \
                   BT 0 1 -1 0 60 300 Tm /I 12 Tf (x) Tj /S 12 Tf (\") Tj /R 12 Tf (2) Tj \
                   /R 7 Tf 5 Ts (3) Tj ET";
    assert_eq!(zones_of(content), ["x≤23"]);
    let zone = &hidden(&drawn(content), 0)[0];
    let (x0, y0, x1, y1) = zone.quad.bounds();
    assert!(zone.display, "nothing else is on its line");
    // It is a line high from left to right, its baseline at 60, and runs up
    // from 300: Times' `x`, Symbol's `≤` and two of Times' digits.
    let long = 12.0 * (0.444 + 0.549 + 0.5) + 7.0 * 0.5;
    assert!(
        (44.0..55.0).contains(&x0) && (60.0..61.0).contains(&x1),
        "{zone:?}"
    );
    assert!((y0 - 300.0).abs() < 1.0 && (y1 - 300.0 - long).abs() < 1.0);

    // A line at any other angle is no formula's here.
    let leaning = content.replace("0 1 -1 0 60 300", "0.8 0.6 -0.6 0.8 60 300");
    assert_eq!(zones_of(&leaning), Vec::<String>::new());
}

/// A delimiter drawn as the parts of the Symbol face is one fence, and what
/// stands between it and its partner is the formula's, words too.
#[test]
fn the_parts_of_a_delimiter_are_one_fence() {
    // Each side is a top, a middle and a foot, lapping a little: a part is
    // 12 to 15 points tall at this size.
    let mut content = String::from("BT /S 12 Tf ");
    for (x, parts) in [(100.0, ['%', '&', '\'']), (150.0, ['(', ')', '*'])] {
        for (at, part) in parts.into_iter().enumerate() {
            let escape = if "()".contains(part) { "\\" } else { "" };
            let y = 420.0 - 11.1 * at as f64;
            content += &format!("1 0 0 1 {x} {y} Tm ({escape}{part}) Tj ");
        }
    }
    content += "/R 12 Tf 1 0 0 1 108 414 Tm (one) Tj 1 0 0 1 108 398 Tm (two) Tj \
                1 0 0 1 160 406 Tm (follows) Tj ET";
    let zones = zones_of(&content);
    assert_eq!(zones.len(), 1, "{zones:?}");
    let mut letters: Vec<char> = zones[0].chars().filter(char::is_ascii_alphabetic).collect();
    letters.sort_unstable();
    assert_eq!(letters.iter().collect::<String>(), "enootw");
    assert_eq!(zones[0].chars().count(), 12);
}

/// The lines of a ruled table divide no fraction, and a formula in a cell is
/// the cell's alone, though the next one stands nearer than a word.
#[test]
fn a_ruled_tables_lines_are_no_formulas_bars() {
    let face = MathFace::committed();
    let cell = |formula: &Formula| {
        let math = math(formula, false);
        format!("<td style=\"border: 1px solid\">{math}</td>")
    };
    let rows: String = STACKED
        .chunks(2)
        .map(|row| format!("<tr>{}</tr>", row.iter().map(cell).collect::<String>()))
        .collect();
    let document = laid_out(
        Some(&face),
        &format!("<table style=\"border-collapse: collapse\">{rows}</table>"),
    );
    assert!(document.page(0).expect("a page").table_rules().rules.len() > 20);
    let mut found = 0;
    for index in 0..document.page_count() {
        let text = document.page(index).expect("a page").text();
        let zones = hidden(&document, index);
        let zones: Vec<String> = zones.iter().map(|zone| read(&text, &zone.chars)).collect();
        let known: Vec<String> = known(&document, index)
            .iter()
            .map(|(_, chars)| read(&text, chars))
            .collect();
        assert_eq!(zones, known, "page {index}");
        found += known.len();
    }
    assert_eq!(found, STACKED.len());
}

/// A file of the committed face, whole, as `/M`, with `content` on a page and
/// Times-Roman as `/R`: a subset this engine writes has no `MATH` table.
fn whole_face(content: &str) -> Document {
    let face = MathFace::committed();
    let width = |code: u8| match char::from(code) {
        c if content.contains(c) => face.glyph(c).advance,
        _ => 0.0,
    };
    let widths: Vec<String> = (32..127).map(|code| width(code).to_string()).collect();
    let stream = |dict: &str, bytes: &[u8]| {
        let mut object = format!("<< {dict} /Length {} >>\nstream\n", bytes.len()).into_bytes();
        object.extend_from_slice(bytes);
        object.extend_from_slice(b"\nendstream");
        object
    };
    let objects: [Vec<u8>; 8] = [
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
          /Resources << /Font << /R 5 0 R /M 6 0 R >> >> >>"
            .to_vec(),
        stream("", content.as_bytes()),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman /Encoding /WinAnsiEncoding >>"
            .to_vec(),
        format!(
            "<< /Type /Font /Subtype /TrueType /BaseFont /Mathematics /FirstChar 32 /LastChar 126 \
             /Widths [{}] /Encoding /WinAnsiEncoding /FontDescriptor 7 0 R >>",
            widths.join(" ")
        )
        .into_bytes(),
        b"<< /Type /FontDescriptor /FontName /Mathematics /Flags 32 /FontBBox [0 0 1000 1000] \
          /ItalicAngle 0 /Ascent 900 /Descent -200 /CapHeight 700 /StemV 80 /FontFile2 8 0 R >>"
            .to_vec(),
        stream(&format!("/Length1 {}", face.sfnt.len()), &face.sfnt),
    ];
    let mut file = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (at, object) in objects.iter().enumerate() {
        offsets.push(file.len());
        file.extend_from_slice(format!("{} 0 obj\n", at + 1).as_bytes());
        file.extend_from_slice(object);
        file.extend_from_slice(b"\nendobj\n");
    }
    let start = file.len();
    file.extend_from_slice(b"xref\n0 9\n0000000000 65535 f \n");
    for offset in offsets {
        file.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    file.extend_from_slice(
        format!("trailer\n<< /Size 9 /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n").as_bytes(),
    );
    Document::open(file).expect("the file opens")
}

/// A face that carries a `MATH` table is one mathematics is set in, whatever
/// is written in it: `x = 1 + 2` is a formula there and a sentence beside it.
/// A face the page sets its words in is a text face, table or none.
#[test]
fn a_face_with_a_mathematics_table_sets_formulas() {
    let read_in = |content: &str| {
        let document = whole_face(content);
        let text = document.page(0).expect("a page").text();
        hidden(&document, 0)
            .iter()
            .map(|zone| read(&text, &zone.chars))
            .collect::<Vec<String>>()
    };
    let line = |font: &str, y: u32, text: &str| {
        format!("BT /{font} 12 Tf 1 0 0 1 72 {y} Tm ({text}) Tj ET ")
    };
    let both = line("M", 700, "x = 1 + 2") + &line("R", 650, "x = 1 + 2");
    assert_eq!(read_in(&both), ["x=1+2"]);
    let words = line("M", 700, "a page of words and x = 1 + 2");
    assert_eq!(read_in(&words), Vec::<String>::new());
}

/// A formula the structure tree states is answered from it, in the page's
/// order among the ones read from the page, and one with nothing to say it is
/// mathematics but the tree is answered from the tree alone.
#[test]
fn a_stated_formula_is_answered_from_the_tree() {
    let plain = formula("<mi>x</mi><mo>=</mo><mn>1</mn><mo>+</mo><mn>2</mn>");
    let telling = formula("<mi>x</mi><mo>≤</mo><mn>1</mn>");
    let document = laid_out(
        None,
        &format!(
            "<p>Let {} hold.</p>{}<p>And y ≥ 3.</p>{}",
            math(&plain, false),
            math(&telling, true),
            math(&plain, true),
        ),
    );
    let page = document.page(0).expect("a page");
    let text = page.text();
    let tell = |options: &MathOptions| -> Vec<(MathSource, bool, String)> {
        page.math(options)
            .iter()
            .map(|zone| (zone.source, zone.display, read(&text, &zone.chars)))
            .collect()
    };
    let (stated, inferred) = (MathSource::Stated, MathSource::Inferred);
    assert_eq!(
        tell(&MathOptions::default()),
        [
            (stated, false, "x=1+2".to_owned()),
            (stated, true, "x≤1".to_owned()),
            (inferred, false, "y≥3".to_owned()),
            (stated, true, "x=1+2".to_owned()),
        ]
    );
    let hide = MathOptions {
        hide_structure: true,
    };
    assert_eq!(
        tell(&hide),
        [
            (inferred, true, "x≤1".to_owned()),
            (inferred, false, "y≥3".to_owned()),
        ]
    );
}

/// Glyphs heaped on one another are not compared for ever: the page's
/// mathematics is one zone that is not read. And a page of more rules than
/// are read says that a formula on it may want a bar.
#[test]
fn a_page_past_its_bounds_says_so() {
    let mut heap = String::from("BT /S 12 Tf ");
    for _ in 0..20_000 {
        heap += "1 0 0 1 300 400 Tm (!) Tj ";
    }
    heap += "ET";
    let zones = hidden(&drawn(&heap), 0);
    assert_eq!(zones.len(), 1);
    assert_eq!(
        zones[0].warnings,
        [MathWarning::ZoneTooLarge { glyphs: 20_000 }]
    );

    let rules = tinker_pdf::tables::MAX_TABLE_RULES + 1;
    let mut ruled =
        String::from("BT /I 12 Tf 72 700 Td (x) Tj /S 12 Tf (!) Tj /I 12 Tf (y) Tj ET ");
    for at in 0..rules {
        ruled += &format!("72 {} 9 0.5 re f ", 20 + at % 500);
    }
    let zones = hidden(&drawn(&ruled), 0);
    assert_eq!(zones.len(), 1);
    assert_eq!(zones[0].warnings, [MathWarning::RulesUnread { rules }]);
}
