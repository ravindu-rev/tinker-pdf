//! What each limit of a book stops that is told by how a page is set: its direction, its
//! formulas, its features and its drawings.

use tinker_pdf::epub::SpineDefect;
use tinker_pdf::{ArchiveWarning, OpenOptions, RenderOptions};
use tinker_pdf_svg::{Refusal, Warning};

use super::archives::says;
use super::books::has_defect;
use super::books_support::book::{packaged_book, styled_book};
use super::mathematics::face::{data_url, MathFace};
use super::{made, Case};

// ---- features (CSS Fonts 4, 6.12) ---------------------------------------------------------

/// A page whose text has so many features off, none of which its face has.
fn features(count: usize) -> Vec<u8> {
    let tags: Vec<String> = (0..count).map(|at| format!("\"a{at:03}\" 0")).collect();
    let style = format!("p {{ font-feature-settings: {} }}", tags.join(", "));
    styled_book("en", &style, "<p>last</p>")
}

/// Whether the report tells of a list of features that was not taken.
fn leaves_out_features(file: &[u8], options: &OpenOptions) -> bool {
    says(file, options, |warning| {
        let of = "font-feature-settings";
        matches!(warning, ArchiveWarning::UnimplementedProperty { property, .. } if *property == of)
    })
}

// ---- direction (UAX #9) ----------------------------------------------------------------------

/// Whether the mark is behind the word on the page, where the text has them from right to left
/// and so before it.
fn is_left_to_right(file: &[u8], options: &OpenOptions) -> bool {
    let text = made(file, options).page(0).expect("it has a page").text();
    let place = |of: &str| {
        let lines = text.blocks().iter().flat_map(|block| &block.lines);
        let mut chars = lines.flat_map(|line| &line.chars);
        let found = chars.find(|said| said.text == of);
        found.expect("it is on the page").origin.0
    };
    place("a") < place("!")
}

// ---- formulas (MathML Core, 3.2.4) ----------------------------------------------------------

/// A fence round something of 2 400 pixels' height, in type of `size` pixels.
fn fenced(size: u32) -> Vec<u8> {
    let face = data_url(&MathFace::committed().sfnt);
    let style = format!(
        "@font-face {{ font-family: M; src: url({face}) }} math {{ font-family: M }} \
         body {{ margin: 0; font-size: {size}px }}"
    );
    let body = r#"<p><math xmlns="http://www.w3.org/1998/Math/MathML"><mrow><mo>(</mo><mspace
        width="1px" height="1200px" depth="1200px"/></mrow></math></p>"#;
    styled_book("en", &style, body)
}

/// Whether the fence is less high than what it is round.
fn is_short(file: &[u8], options: &OpenOptions) -> bool {
    let mut options = options.clone();
    options.page = (200.0, 3_000.0);
    let page = made(file, &options).page(0).expect("it has a page");
    let drawn = page.render(&RenderOptions::default());
    let rows = drawn.data.chunks(drawn.stride);
    let inked = rows
        .filter(|row| row.iter().any(|byte| *byte < 255))
        .count();
    inked < 1_700
}

// ---- drawings (SVG 2) -------------------------------------------------------------------------

/// A book of one page, which is a drawing with this in it.
fn drawing(inside: &str) -> Vec<u8> {
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="99" height="99">{inside}</svg>"##
    );
    let manifest = r#"<item id="c" href="c.svg" media-type="image/svg+xml"/>"#;
    packaged_book(
        manifest,
        r#"<itemref idref="c"/>"#,
        &[("EPUB/c.svg", svg.as_bytes())],
    )
}

fn is_refused_as(file: &[u8], options: &OpenOptions, refusal: Refusal) -> bool {
    has_defect(file, options, &SpineDefect::SvgUnreadable(refusal))
}

fn is_too_deep(file: &[u8], options: &OpenOptions) -> bool {
    is_refused_as(file, options, Refusal::TooDeep)
}

fn has_too_many_nodes(file: &[u8], options: &OpenOptions) -> bool {
    is_refused_as(file, options, Refusal::TooManyNodes)
}

fn has_too_many_segments(file: &[u8], options: &OpenOptions) -> bool {
    is_refused_as(file, options, Refusal::TooManySegments)
}

fn has_too_many_uses(file: &[u8], options: &OpenOptions) -> bool {
    is_refused_as(file, options, Refusal::TooManyUses)
}

/// A drawing of one square that is used so many times.
fn used(times: usize) -> Vec<u8> {
    let square = r#"<defs><rect id="r" width="9" height="9"/></defs>"#;
    drawing(&(square.to_owned() + &r##"<use href="#r"/>"##.repeat(times)))
}

/// A drawing of so many elements that no drawing has, the last of them `<last/>`.
fn unknown(count: usize) -> Vec<u8> {
    let each: String = (1..count).map(|at| format!("<u{at}/>")).collect();
    drawing(&(each + "<last/>"))
}

/// Whether the report has nothing of the last of them.
fn leaves_out_a_warning(file: &[u8], options: &OpenOptions) -> bool {
    !says(file, options, |warning| {
        matches!(warning, ArchiveWarning::Svg { warning: Warning::ElementUnknown(name), .. }
            if name == "last")
    })
}

pub fn cases() -> Vec<Case> {
    vec![
        Case::lower(
            "css.max_feature_settings",
            1,
            || features(2),
            leaves_out_features,
        ),
        Case::higher(
            "css.max_feature_settings",
            40,
            || features(33),
            leaves_out_features,
        ),
        Case::lower(
            "layout.max_embedding_depth",
            0,
            || styled_book("en", "", r#"<p>x <span dir="rtl">ab!</span></p>"#),
            is_left_to_right,
        ),
        Case::lower(
            "layout.max_math_assembly_glyphs",
            3,
            || fenced(20),
            is_short,
        ),
        Case::higher(
            "layout.max_math_assembly_glyphs",
            10_000,
            || fenced(1),
            is_short,
        ),
        Case::lower("svg.max_depth", 2, || drawing("<g><g/></g>"), is_too_deep),
        Case::lower(
            "svg.max_nodes",
            3,
            || drawing(&"<g/>".repeat(3)),
            has_too_many_nodes,
        ),
        Case::higher(
            "svg.max_nodes",
            70_000,
            || drawing(&"<g/>".repeat(65_536)),
            has_too_many_nodes,
        ),
        Case::lower(
            "svg.max_segments",
            2,
            || drawing(r#"<path d="M0 0h9v9h-9z"/>"#),
            has_too_many_segments,
        ),
        Case::lower("svg.max_uses", 1, || used(2), has_too_many_uses),
        Case::higher("svg.max_uses", 5_000, || used(4_097), has_too_many_uses),
        Case::lower("svg.max_warnings", 1, || unknown(2), leaves_out_a_warning),
        Case::higher(
            "svg.max_warnings",
            300,
            || unknown(257),
            leaves_out_a_warning,
        ),
    ]
}
