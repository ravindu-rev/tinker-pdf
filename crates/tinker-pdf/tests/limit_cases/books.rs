//! What each limit of a book stops: its package, its markup, its style sheets, its layout and
//! its drawings.

use tinker_pdf::epub::package::FallbackDefect;
use tinker_pdf::epub::typeface::FaceDefect;
use tinker_pdf::epub::xhtml::MarkupDefect;
use tinker_pdf::epub::SpineDefect;
use tinker_pdf::{ArchiveWarning, OpenOptions, RenderOptions};
use tinker_pdf_font::woff::WoffError;

use super::archives::{is_too_large, says};
use super::books_support::book::{chapter, chapters_book, packaged_book, styled_book};
use super::books_support::typeface::{as_woff, boxy_font};
use super::books_support::{ocf_zip, OcfEntry};
use super::{made, opened, Case};
use crate::written_support::synthesised;

/// The manifest's item for a chapter.
fn item(id: &str, href: &str) -> String {
    format!(r#"<item id="{id}" href="{href}" media-type="application/xhtml+xml"/>"#)
}

/// Whether the words of the first page are all of the book's but its last, `last`.
fn has_no_last(file: &[u8], options: &OpenOptions) -> bool {
    let page = made(file, options).page(0).expect("it has a page");
    !page.text().plain_text().contains("last")
}

/// Whether the pages say of a chapter that it has this defect.
pub fn has_defect(file: &[u8], options: &OpenOptions, wanted: &SpineDefect) -> bool {
    let doc = synthesised("a book under a limit", opened(file, options));
    let report = doc.archive().expect("it was made of a book");
    let mut told = report.warnings().iter();
    told.any(|it| matches!(it, ArchiveWarning::SpinePage { defect, .. } if *defect == *wanted))
}

// ---- the package ----------------------------------------------------------------------------

/// A book of one chapter whose spine names it `times`, and an item beside it `more` times.
fn package(more: usize, times: usize) -> Vec<u8> {
    let mut manifest = item("c", "c.xhtml");
    (0..more).for_each(|at| manifest.push_str(&item(&format!("i{at}"), "c.xhtml")));
    let spine = r#"<itemref idref="c"/>"#.to_owned() + &r#"<itemref idref="x"/>"#.repeat(times - 1);
    let chapter = chapter("", "<p>last</p>");
    packaged_book(&manifest, &spine, &[("EPUB/c.xhtml", &chapter)])
}

/// A book whose spine names an item that so many others stand in for, one after another, the
/// last of them the chapter.
fn fallbacks(count: usize) -> Vec<u8> {
    let mut manifest = item(&format!("f{count}"), "c.xhtml");
    for at in 0..count {
        manifest.push_str(&format!(
            r#"<item id="f{at}" href="{at}.bin" media-type="application/x-none" fallback="f{}"/>"#,
            at + 1
        ));
    }
    let chapter = chapter("", "<p>last</p>");
    packaged_book(
        &manifest,
        r#"<itemref idref="f0"/>"#,
        &[("EPUB/c.xhtml", &chapter)],
    )
}

fn falls_too_far(file: &[u8], options: &OpenOptions) -> bool {
    has_defect(
        file,
        options,
        &SpineDefect::Fallback(FallbackDefect::TooDeep),
    )
}

/// A book whose table of contents is this list.
fn with_contents(list: &str) -> Vec<u8> {
    let manifest = item("c", "c.xhtml")
        + r#"<item id="n" href="n.xhtml" media-type="application/xhtml+xml" properties="nav"/>"#;
    let nav = chapter("", &format!(r#"<nav epub:type="toc">{list}</nav>"#));
    let chapter = chapter("", "<p>last</p>");
    packaged_book(
        &manifest,
        r#"<itemref idref="c"/>"#,
        &[("EPUB/c.xhtml", &chapter), ("EPUB/n.xhtml", &nav)],
    )
}

const ENTRY: &str = r#"<li><a href="c.xhtml">Entry</a></li>"#;

/// Whether the outline has less than two entries under its first.
fn has_no_second_level(file: &[u8], options: &OpenOptions) -> bool {
    let outline = made(file, options).outline();
    outline.iter().all(|entry| entry.children.is_empty())
}

/// Whether the last of the entries is missing.
fn has_no_last_entry(file: &[u8], options: &OpenOptions) -> bool {
    let outline = made(file, options).outline();
    outline.last().is_none_or(|entry| entry.title != "Last")
}

/// A book of so many entries, the last of them called so.
fn entries(count: usize) -> Vec<u8> {
    let last = ENTRY.replace("Entry", "Last");
    with_contents(&format!("<ol>{}{last}</ol>", ENTRY.repeat(count - 1)))
}

/// A chapter set in a face that is in a WOFF container.
fn in_a_packed_face() -> Vec<u8> {
    chapters_book(&[("Boxy", &as_woff(&boxy_font()))], 20, "", &["last"])
}

fn is_face_too_large(file: &[u8], options: &OpenOptions) -> bool {
    says(file, options, |warning| {
        matches!(
            warning,
            ArchiveWarning::FontFace {
                defect: FaceDefect::PackedContainer {
                    why: WoffError::ExceedsOutputLimit { .. },
                    ..
                },
                ..
            }
        )
    })
}

fn of_packages() -> Vec<Case> {
    vec![
        Case::lower("formats.max_ocf_path_len", 10, || package(0, 1), is_refused),
        Case::lower(
            "formats.max_epub_manifest_items",
            1,
            || package(1, 1),
            is_too_large,
        ),
        Case::higher(
            "formats.max_epub_manifest_items",
            10_000,
            || package(8_192, 1),
            is_too_large,
        ),
        Case::lower(
            "formats.max_epub_spine_items",
            1,
            || package(0, 2),
            is_too_large,
        ),
        Case::higher(
            "formats.max_epub_spine_items",
            5_000,
            || package(0, 4_097),
            is_too_large,
        ),
        Case::lower(
            "formats.max_epub_fallback_depth",
            1,
            || fallbacks(2),
            falls_too_far,
        ),
        Case::higher(
            "formats.max_epub_fallback_depth",
            20,
            || fallbacks(17),
            falls_too_far,
        ),
        Case::lower(
            "formats.max_nav_depth",
            1,
            || {
                with_contents(&format!(
                    "<ol><li><a href=\"c.xhtml\">A</a><ol>{ENTRY}</ol></li></ol>"
                ))
            },
            has_no_second_level,
        ),
        Case::lower(
            "formats.max_nav_siblings",
            1,
            || entries(2),
            has_no_last_entry,
        ),
        Case::higher(
            "formats.max_nav_siblings",
            5_000,
            || entries(4_097),
            has_no_last_entry,
        ),
        Case::lower(
            "formats.max_unpacked_face",
            100,
            in_a_packed_face,
            is_face_too_large,
        ),
    ]
}

fn is_refused(file: &[u8], options: &OpenOptions) -> bool {
    super::archives::refused(file, options).is_some()
}

// ---- markup (XML 1.0, HTML 13.2) ------------------------------------------------------------

/// A book of one chapter with this body.
fn of_body(body: &str) -> Vec<u8> {
    styled_book("en", "", body)
}

/// A book whose container's own document has so many elements that say nothing.
fn padded_container(elements: usize) -> Vec<u8> {
    let container = format!(
        concat!(
            r#"<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">"#,
            r#"{}<rootfiles><rootfile full-path="EPUB/content.opf" "#,
            r#"media-type="application/oebps-package+xml"/></rootfiles></container>"#
        ),
        "<a/>".repeat(elements)
    );
    let package = concat!(
        r#"<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="i">"#,
        r#"<metadata xmlns:dc="http://purl.org/dc/elements/1.1/"/><manifest>"#,
        r#"<item id="c" href="c.xhtml" media-type="application/xhtml+xml"/></manifest>"#,
        r#"<spine><itemref idref="c"/></spine></package>"#
    );
    let entries = [
        OcfEntry::stored("mimetype", b"application/epub+zip"),
        OcfEntry::deflated("META-INF/container.xml", container.as_bytes()),
        OcfEntry::deflated("EPUB/content.opf", package.as_bytes()),
        OcfEntry::deflated("EPUB/c.xhtml", &chapter("", "<p>last</p>")),
    ];
    ocf_zip(&entries, &[0, 1, 2, 3])
}

/// So many attributes of one element.
fn attributes(count: usize) -> Vec<u8> {
    let attributes: String = (0..count).map(|at| format!(r#" a{at}="""#)).collect();
    of_body(&format!("<p{attributes}>last</p>"))
}

/// An element whose name is so long.
fn long_name(letters: usize) -> Vec<u8> {
    let name = "x".repeat(letters);
    of_body(&format!("<p><{name}>last</{name}></p>"))
}

/// Whether a loose file's markup was read only as far as a cap.
fn is_cut_off(file: &[u8], options: &OpenOptions) -> bool {
    says(file, options, |warning| {
        let cut = MarkupDefect::Truncated;
        matches!(warning, ArchiveWarning::Markup { defect, .. } if *defect == cut)
    })
}

/// An HTML file of nested cells, each of which leaves so many elements to be opened again
/// (13.2.4.3) in the paragraph that it closes.
fn cells(count: usize, left_open: usize) -> Vec<u8> {
    let bold: String = (0..left_open).map(|at| format!("<b a={at}>")).collect();
    let cell = format!("<table><tr><td><p>{bold}x</p>");
    format!("<!DOCTYPE html><title>T</title>{}", cell.repeat(count)).into_bytes()
}

fn of_markup() -> Vec<Case> {
    vec![
        Case::lower(
            "xml.max_depth",
            5,
            || of_body("<div><div><div><div>last</div></div></div></div>"),
            has_no_last,
        ),
        Case::lower("xml.max_attributes", 10, || attributes(11), has_no_last),
        Case::higher("xml.max_attributes", 300, || attributes(257), has_no_last),
        Case::lower("xml.max_name_len", 20, || long_name(21), has_no_last),
        Case::higher("xml.max_name_len", 2_048, || long_name(1_025), has_no_last),
        Case::lower(
            "xml.max_tokens",
            200,
            || of_body(&format!("<p>{}last</p>", "<b></b>".repeat(100))),
            has_no_last,
        ),
        Case::higher(
            "xml.max_tokens",
            1 << 21,
            || padded_container(1 << 19),
            is_refused,
        ),
        Case::lower(
            "xml.max_html_active_formatting",
            2,
            || cells(1, 3),
            is_cut_off,
        ),
        Case::higher(
            "xml.max_html_active_formatting",
            2_000,
            || cells(6, 200),
            is_cut_off,
        ),
        Case::lower(
            "xml.max_html_clone_bytes",
            10,
            || b"<!DOCTYPE html><p><b title='of twenty letters or so'>x</p><p>y</p>".to_vec(),
            is_cut_off,
        ),
    ]
}

// ---- style sheets (CSS) -----------------------------------------------------------------------

/// The pixel at this place of the first page, whose margin is none.
fn pixel(file: &[u8], options: &OpenOptions, at: (usize, usize)) -> [u8; 3] {
    let page = made(file, options).page(0).expect("it has a page");
    let drawn = page.render(&RenderOptions::default());
    let at = at.1 * drawn.stride + at.0 * drawn.components();
    [drawn.data[at], drawn.data[at + 1], drawn.data[at + 2]]
}

/// Whether the page is not red where the sheet has it so.
fn is_not_red(file: &[u8], options: &OpenOptions) -> bool {
    pixel(file, options, (100, 100)) != [255, 0, 0]
}

/// A page that the last rule of its sheet, after `before`, has red.
fn red_after(before: &str) -> Vec<u8> {
    let style = format!("{before} html {{ background: #ff0000 }}");
    styled_book("en", &style, "<p>last</p>")
}

/// So many levels of sheets that each import the next, the last of which has a box red.
fn imports(levels: usize) -> Vec<u8> {
    let manifest = item("c", "c.xhtml");
    let head = r#"<link rel="stylesheet" href="s0.css"/>"#;
    let chapter = chapter(head, "<p></p>");
    let sheets: Vec<(String, String)> = (0..=levels)
        .map(|at| {
            let next = format!("@import 's{}.css';", at + 1);
            let last = "p { height: 300px; background: #ff0000 }".to_owned();
            (
                format!("EPUB/s{at}.css"),
                if at < levels { next } else { last },
            )
        })
        .collect();
    let mut files = vec![("EPUB/c.xhtml", chapter.as_slice())];
    files.extend(
        sheets
            .iter()
            .map(|(name, sheet)| (name.as_str(), sheet.as_bytes())),
    );
    packaged_book(&manifest, r#"<itemref idref="c"/>"#, &files)
}

/// A page whose paragraph so many shadows are within, the first of them all of it and red.
fn shadows(count: usize) -> Vec<u8> {
    let more = ", 0 0 #0000ff".repeat(count - 1);
    boxed(&format!("box-shadow: inset 0 0 0 200px #ff0000{more}"))
}

/// A page whose paragraph is a square of this style in its corner.
fn boxed(style: &str) -> Vec<u8> {
    let style =
        format!("body {{ margin: 0 }} p {{ margin: 0; width: 300px; height: 300px; {style} }}");
    styled_book("en", &style, "<p></p>")
}

/// The same, whose ground is a gradient of so many stops, all of them red.
fn stops(count: usize) -> Vec<u8> {
    let stops = vec!["#ff0000"; count].join(", ");
    boxed(&format!("background: linear-gradient({stops})"))
}

fn is_not_styled(file: &[u8], options: &OpenOptions) -> bool {
    has_defect(file, options, &SpineDefect::NotStyled)
}

fn is_sheet_refused(file: &[u8], options: &OpenOptions) -> bool {
    says(file, options, |warning| {
        matches!(warning, ArchiveWarning::StylesheetRefused { .. })
    })
}

/// A chapter of so many elements that so many rules are held to.
fn matched(elements: usize, rules: usize) -> Vec<u8> {
    let elements = r#"<i class="x"></i>"#.repeat(elements);
    styled_book("en", &".x { }".repeat(rules), &elements)
}

fn of_sheets() -> Vec<Case> {
    vec![
        Case::lower(
            "css.max_bytes",
            100,
            || red_after(&" ".repeat(100)),
            is_sheet_refused,
        ),
        Case::higher(
            "css.max_bytes",
            16 << 20,
            || red_after(&" ".repeat(8 << 20)),
            is_sheet_refused,
        ),
        Case::lower(
            "css.max_tokens",
            50,
            || red_after(&"a{}".repeat(20)),
            is_sheet_refused,
        ),
        Case::lower(
            "css.max_rules",
            10,
            || red_after(&"a{}".repeat(10)),
            is_sheet_refused,
        ),
        Case::higher(
            "css.max_rules",
            30_000,
            || red_after(&"a{}".repeat(20_000)),
            is_sheet_refused,
        ),
        Case::lower(
            "css.max_declarations",
            10,
            || red_after(&format!("a {{ {} }}", "color: red;".repeat(10))),
            is_sheet_refused,
        ),
        Case::higher(
            "css.max_declarations",
            200_000,
            || red_after(&format!("a {{ {} }}", "color: red;".repeat(100_000))),
            is_sheet_refused,
        ),
        Case::lower(
            "css.max_selector_parts",
            1,
            || {
                let style = "p { height: 300px } body p { background: #ff0000 }";
                styled_book("en", style, "<p></p>")
            },
            is_not_red,
        ),
        Case::lower("css.max_import_depth", 1, || imports(2), is_not_red),
        Case::lower("css.max_elements", 10, || matched(10, 0), is_not_styled),
        Case::higher(
            "css.max_elements",
            70_000,
            || matched(65_536, 0),
            is_not_styled,
        ),
        Case::lower("css.max_matches", 100, || matched(10, 11), is_not_styled),
        Case::higher(
            "css.max_matches",
            1 << 26,
            || matched(2_000, 2_001),
            is_not_styled,
        ),
        Case::lower("css.max_shadows", 1, || shadows(2), is_not_red),
        Case::higher("css.max_shadows", 40, || shadows(33), is_not_red),
        Case::lower("css.max_gradient_stops", 2, || stops(3), is_not_red),
        Case::higher("css.max_gradient_stops", 40, || stops(33), is_not_red),
    ]
}

// ---- layout -------------------------------------------------------------------------------------

fn is_not_laid_out(file: &[u8], options: &OpenOptions) -> bool {
    has_defect(file, options, &SpineDefect::NotFragmented)
}

/// So many squares that float, each looking for its place among those before it.
fn floats(count: usize) -> Vec<u8> {
    styled_book(
        "en",
        "i { float: left; width: 9px; height: 9px }",
        &"<i></i>".repeat(count),
    )
}

fn of_layout() -> Vec<Case> {
    vec![
        Case::lower(
            "layout.max_depth",
            4,
            || of_body("<div><div><div><div>last</div></div></div></div>"),
            is_not_laid_out,
        ),
        Case::lower(
            "layout.max_boxes",
            10,
            || of_body(&"<p>a</p>".repeat(10)),
            is_not_laid_out,
        ),
        Case::lower(
            "layout.max_break_work",
            10,
            || of_body("<p>twenty letters or more</p>"),
            is_not_laid_out,
        ),
        Case::lower(
            "layout.max_layout_work",
            100,
            || floats(100),
            is_not_laid_out,
        ),
        Case::lower(
            "layout.max_pages",
            1,
            || {
                styled_book(
                    "en",
                    "p { page-break-after: always }",
                    "<p>a</p><p>last</p>",
                )
            },
            is_not_laid_out,
        ),
    ]
}

pub fn cases() -> Vec<Case> {
    let mut cases = of_packages();
    cases.extend(of_markup());
    cases.extend(of_sheets());
    cases.extend(of_layout());
    cases
}
