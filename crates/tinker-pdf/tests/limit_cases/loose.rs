//! What each limit of a document that is no PDF stops: its pictures, its pages, a fixed
//! document's parts, and what a gzip file, a text, Markdown and a mail hold.

use tinker_pdf::standalone::TranslationDefect;
use tinker_pdf::xps::XpsElementDefect;
use tinker_pdf::{ArchiveRefusal, ArchiveWarning, GzipRefusal, OpenError, OpenOptions};
use tinker_pdf_filters::{crc32, deflate, zlib_compress};

use super::archives::{is_placeholder, is_too_large, refused, says};
use super::packages::{
    archive, binary_part, disagreeing_font, distinct_pixels, document, one_page_package, part,
    rgb_png, with, zip, Damage, ZipFile, XPS_NS,
};
use super::{made, Case, Document};
use crate::written_support::synthesised;

/// The name and the bytes of each file of a comic.
fn comic(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let files: Vec<ZipFile> = files
        .iter()
        .map(|(name, data)| ZipFile::stored(name, data))
        .collect();
    zip(&files, Damage::None)
}

// ---- pictures -----------------------------------------------------------------------------

/// A PNG picture 8 points square, in colour.
fn png() -> Vec<u8> {
    comic(&[("a.png", rgb_png(8, 8, &distinct_pixels(8, 8)))])
}

/// As many points as are past the default, which one bit has each.
const LARGE: u32 = 5_900;

/// The rows of a picture so large, all of them black.
fn black_rows(filter: usize) -> Vec<u8> {
    zlib_compress(&vec![
        0;
        (filter + LARGE.div_ceil(8) as usize) * LARGE as usize
    ])
}

/// One chunk of a PNG file (PNG 5.3).
fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let length = u32::try_from(data.len()).expect("a chunk is short");
    let kept = [kind.as_slice(), data].concat();
    let check = crc32(&kept);
    [&length.to_be_bytes(), kept.as_slice(), &check.to_be_bytes()].concat()
}

/// A PNG picture of one bit to a point (PNG 11.2.2), whose data is taken as it is.
fn large_png() -> Vec<u8> {
    let mut header = [LARGE.to_be_bytes(), LARGE.to_be_bytes()].concat();
    header.extend_from_slice(&[1, 0, 0, 0, 0]);
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend(chunk(b"IHDR", &header));
    png.extend(chunk(b"IDAT", &black_rows(1)));
    png.extend(chunk(b"IEND", &[]));
    comic(&[("a.png", png)])
}

/// A TIFF picture (TIFF 6.0) `side` points square, of one bit to each, in one strip that is
/// compressed as `coded`.
fn tiff_of(side: u32, coded: &[u8]) -> Vec<u8> {
    let strip_at = 8 + 2 + 12 * 9 + 4;
    let entries: [(u16, u16, u32, u32); 9] = [
        (256, 4, 1, side),
        (257, 4, 1, side),
        (258, 3, 1, 1),
        (259, 3, 1, 8),
        (262, 3, 1, 1),
        (273, 4, 1, strip_at),
        (277, 3, 1, 1),
        (278, 4, 1, side),
        (
            279,
            4,
            1,
            u32::try_from(coded.len()).expect("a short strip"),
        ),
    ];
    let mut tiff = b"II\x2a\x00\x08\x00\x00\x00\x09\x00".to_vec();
    for (tag, kind, count, value) in entries {
        tiff.extend_from_slice(&tag.to_le_bytes());
        tiff.extend_from_slice(&kind.to_le_bytes());
        tiff.extend_from_slice(&count.to_le_bytes());
        tiff.extend_from_slice(&value.to_le_bytes());
    }
    tiff.extend_from_slice(&[0; 4]);
    tiff.extend_from_slice(coded);
    comic(&[("a.tif", tiff)])
}

/// A picture that the filters' own suites have, by its name there.
fn fixture(name: &str) -> Vec<u8> {
    let images = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../tinker-pdf-filters/tests/images"
    );
    let path = std::path::Path::new(images).join(name);
    std::fs::read(&path).unwrap_or_else(|why| panic!("{}: {why}", path.display()))
}

/// Whether the picture is a page and the frames after its first are not.
fn has_one_page(file: &[u8], options: &OpenOptions) -> bool {
    made(file, options).page_count() == 1
}

fn of_pictures() -> Vec<Case> {
    vec![
        Case::lower("images.max_png_samples", 100, png, is_placeholder),
        Case::higher("images.max_png_samples", 1 << 28, large_png, is_placeholder),
        Case::lower(
            "images.max_tiff_samples",
            63,
            || tiff_of(8, &zlib_compress(&[0x5a; 8])),
            is_placeholder,
        ),
        Case::higher(
            "images.max_tiff_samples",
            1 << 28,
            || tiff_of(LARGE, &black_rows(0)),
            is_placeholder,
        ),
        Case::lower(
            "images.max_bmp_samples",
            90,
            || comic(&[("a.bmp", fixture("bmp/pillow-rgb-13x7.bmp"))]),
            is_placeholder,
        ),
        Case::lower(
            "images.max_gif_samples",
            90,
            || comic(&[("a.gif", fixture("gif/pillow-palette-13x7.gif"))]),
            is_placeholder,
        ),
        Case::lower(
            "images.max_webp_samples",
            90,
            || comic(&[("a.webp", fixture("webp/pillow-lossless-rgb-13x7.webp"))]),
            is_placeholder,
        ),
        Case::lower(
            "images.max_animation_samples",
            300,
            || fixture("gif/pillow-animated-13x7.gif"),
            has_one_page,
        ),
    ]
}

// ---- comics -------------------------------------------------------------------------------

/// So many pictures of one point.
fn pictures(count: usize) -> Vec<u8> {
    let picture = rgb_png(1, 1, &[1, 2, 3]);
    let files = (0..count).map(|at| ZipFile::stored(&format!("{at:05}.png"), &picture));
    zip(&files.collect::<Vec<_>>(), Damage::None)
}

/// A comic whose title is in a `ComicInfo.xml` with so many bytes of a comment.
fn titled(bytes: usize) -> Vec<u8> {
    let info = format!(
        "<ComicInfo><!--{}--><Title>Told</Title></ComicInfo>",
        "x".repeat(bytes)
    );
    comic(&[
        ("a.png", rgb_png(1, 1, &[1, 2, 3])),
        ("ComicInfo.xml", info.into_bytes()),
    ])
}

/// Whether the document has no title.
fn has_no_title(file: &[u8], options: &OpenOptions) -> bool {
    made(file, options).metadata().title.is_none()
}

fn of_comics() -> Vec<Case> {
    vec![
        Case::lower("formats.max_cbz_pages", 1, || pictures(2), is_too_large),
        Case::higher(
            "formats.max_cbz_pages",
            5_000,
            || pictures(4_097),
            is_too_large,
        ),
        Case::lower(
            "formats.max_comic_info_bytes",
            20,
            || titled(2),
            has_no_title,
        ),
        Case::higher(
            "formats.max_comic_info_bytes",
            1 << 20,
            || titled(100_000),
            has_no_title,
        ),
        Case::lower(
            "formats.max_synthesised_pdf",
            1_000,
            || pictures(2),
            is_too_large,
        ),
    ]
}

// ---- fixed documents (ECMA-388) -----------------------------------------------------------

/// A package of one page with this inside it, and these parts beside it.
fn fixed_page(inside: &str, more: &[(&str, &str)]) -> Vec<u8> {
    let page = format!(
        r#"<FixedPage xmlns="{XPS_NS}" xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml"
        Width="96" Height="96" xml:lang="en">{inside}</FixedPage>"#
    );
    let mut parts = with(one_page_package(), "Documents/1/Pages/1.fpage", &page);
    for (name, data) in more {
        parts = with(parts, name, data);
    }
    archive(parts)
}

/// So many parts beside those of the page.
fn parts(more: usize) -> Vec<u8> {
    let mut parts = one_page_package();
    parts.extend((0..more).map(|at| part(&format!("Resources/{at}.txt"), "")));
    archive(parts)
}

/// The one page so many times.
fn fixed_pages(count: usize) -> Vec<u8> {
    let pages = document(&vec!["Pages/1.fpage"; count]);
    archive(with(
        one_page_package(),
        "Documents/1/FixedDocument.fdoc",
        &pages,
    ))
}

/// Two squares of four corners each.
fn two_paths() -> Vec<u8> {
    let path = r##"<Path Fill="#000000" Data="M 0,0 L 9,0 9,9 0,9 Z"/>"##;
    fixed_page(&path.repeat(2), &[])
}

/// Text of three letters, in the face that the fixed documents' own suites have.
fn three_letters() -> Vec<u8> {
    let page = format!(
        r##"<FixedPage xmlns="{XPS_NS}" Width="96" Height="96" xml:lang="en"><Glyphs
        FontUri="/Resources/face.ttf" FontRenderingEmSize="20" OriginX="10" OriginY="50"
        Fill="#000000" UnicodeString="abc"/></FixedPage>"##
    );
    let mut parts = with(one_page_package(), "Documents/1/Pages/1.fpage", &page);
    parts.insert(0, binary_part("Resources/face.ttf", disagreeing_font()));
    archive(parts)
}

/// A square filled with what a dictionary in a part of its own has by the name `B`.
fn of_a_dictionary() -> Vec<u8> {
    let dictionary = format!(
        r##"<ResourceDictionary xmlns="{XPS_NS}"
        xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml"><SolidColorBrush x:Key="B"
        Color="#000000"/></ResourceDictionary>"##
    );
    fixed_page(
        r#"<FixedPage.Resources><ResourceDictionary Source="/Resources/b.dict"/>
        </FixedPage.Resources><Path Fill="{StaticResource B}" Data="M 0,0 L 9,0 9,9 Z"/>"#,
        &[("Resources/b.dict", &dictionary)],
    )
}

/// A square filled with a drawing.
fn of_a_drawing() -> Vec<u8> {
    fixed_page(
        r##"<Path Data="M 0,0 L 90,0 90,90 0,90 Z"><Path.Fill><VisualBrush
        Viewbox="0,0,9,9" Viewport="0,0,90,90" ViewboxUnits="Absolute"
        ViewportUnits="Absolute"><VisualBrush.Visual><Path Fill="#000000"
        Data="M 0,0 L 9,0 9,9 Z"/></VisualBrush.Visual></VisualBrush></Path.Fill></Path>"##,
        &[],
    )
}

/// Whether a brush was nested past what one may be.
fn is_too_deep(file: &[u8], options: &OpenOptions) -> bool {
    says(file, options, |warning| {
        let defect = XpsElementDefect::BrushTooDeep;
        matches!(warning, ArchiveWarning::XpsElement { defect: said, .. } if *said == defect)
    })
}

fn of_fixed_documents() -> Vec<Case> {
    vec![
        Case::lower("formats.max_xps_parts", 3, || parts(0), is_too_large),
        Case::higher(
            "formats.max_xps_parts",
            10_000,
            || parts(8_190),
            is_too_large,
        ),
        Case::lower("formats.max_xps_pages", 1, || fixed_pages(2), is_too_large),
        Case::higher(
            "formats.max_xps_pages",
            5_000,
            || fixed_pages(4_097),
            is_too_large,
        ),
        Case::lower("formats.max_xps_elements", 1, two_paths, is_too_large),
        Case::lower("formats.max_xps_segments", 5, two_paths, is_too_large),
        Case::lower("formats.max_xps_glyphs", 2, three_letters, is_too_large),
        Case::lower(
            "formats.max_xps_resource_depth",
            0,
            of_a_dictionary,
            is_too_deep,
        ),
        Case::lower("formats.max_xps_visual_depth", 0, of_a_drawing, is_too_deep),
    ]
}

// ---- gzip files, markup, texts, Markdown and mails ------------------------------------------

/// A gzip file (RFC 1952).
fn gzipped(data: &[u8]) -> Vec<u8> {
    let length = u32::try_from(data.len()).expect("the data is short");
    let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0xff];
    out.extend(deflate(data));
    out.extend_from_slice(&crc32(data).to_le_bytes());
    out.extend_from_slice(&length.to_le_bytes());
    out
}

/// A drawing that is wrapped so many times.
fn wrapped(times: usize) -> Vec<u8> {
    let drawing = br#"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"/>"#.to_vec();
    (0..times).fold(drawing, |inner, _| gzipped(&inner))
}

fn is_wrapped_too_deep(file: &[u8], options: &OpenOptions) -> bool {
    matches!(
        Document::open_with(file, options),
        Err(OpenError::Gzip(GzipRefusal::TooDeep))
    )
}

fn is_too_much_wrapped(file: &[u8], options: &OpenOptions) -> bool {
    matches!(
        Document::open_with(file, options),
        Err(OpenError::Gzip(GzipRefusal::TooLarge))
    )
}

/// A drawing after so many bytes of a comment.
fn after_a_comment(bytes: usize) -> Vec<u8> {
    let comment = "x".repeat(bytes);
    format!(r#"<!--{comment}--><svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"/>"#)
        .into_bytes()
}

/// A book after as many, alone in a ZIP.
fn book_after_a_comment(bytes: usize) -> Vec<u8> {
    let comment = "x".repeat(bytes);
    let book = format!(
        "<!--{comment}--><FictionBook xmlns=\"http://www.gribuser.ru/xml/fictionbook/2.0\">\
         <body><section><p>Read</p></section></body></FictionBook>"
    );
    comic(&[("a.fb2", book.into_bytes())])
}

/// Whether a ZIP is taken for a comic that has no picture.
fn has_no_picture(file: &[u8], options: &OpenOptions) -> bool {
    refused(file, options) == Some(ArchiveRefusal::NoImages)
}

fn is_nothing(file: &[u8], options: &OpenOptions) -> bool {
    matches!(Document::open_with(file, options), Err(OpenError::NotAPdf))
}

/// Whether a plain text is refused for its length.
fn is_too_long_a_text(file: &[u8], options: &OpenOptions) -> bool {
    is_refused_as_too_large(Document::open_text(file, options))
}

fn is_refused_as_too_large(opened: Result<Document, OpenError>) -> bool {
    match opened {
        Ok(_) => false,
        Err(OpenError::UnsupportedArchive(why)) => why == ArchiveRefusal::TooLarge,
        Err(other) => panic!("{other}"),
    }
}

/// Whether the report of a document that was `made` tells of `defect`.
fn tells_of(made: Result<Document, OpenError>, defect: TranslationDefect) -> bool {
    let made = synthesised("a document under a limit", made.expect("it opens"));
    let report = made.archive().expect("it was made of something");
    let mut told = report.warnings().iter();
    told.any(|it| matches!(it, ArchiveWarning::Translation { defect: of, .. } if of == &defect))
}

fn is_quoted_too_deep(file: &[u8], options: &OpenOptions) -> bool {
    let made = Document::open_markdown(file, options);
    tells_of(made, TranslationDefect::NestingTooDeep)
}

fn has_spent_its_references(file: &[u8], options: &OpenOptions) -> bool {
    let made = Document::open_markdown(file, options);
    tells_of(made, TranslationDefect::ReferenceBudgetSpent)
}

/// A link whose address of so many letters is said once and used so many times.
fn referred_to(letters: usize, times: usize) -> Vec<u8> {
    let address = "a".repeat(letters);
    format!("{}\n\n[x]: /{address}\n", "[x] ".repeat(times)).into_bytes()
}

/// A mail of so many parts, none of which is in another.
fn mail_of(parts: usize) -> Vec<u8> {
    let mut mail = "From: a@example.com\r\nMIME-Version: 1.0\r\n\
                    Content-Type: multipart/mixed; boundary=b\r\n\r\n"
        .to_owned();
    mail.push_str(&"--b\r\n\r\nx\r\n".repeat(parts));
    mail.push_str("--b--\r\n");
    mail.into_bytes()
}

/// A mail whose text is in parts within one another.
fn mail_within(levels: usize) -> Vec<u8> {
    let mut mail = "From: a@example.com\r\nMIME-Version: 1.0\r\n".to_owned();
    for level in 0..levels {
        mail.push_str(&format!(
            "Content-Type: multipart/mixed; boundary=b{level}\r\n\r\n--b{level}\r\n"
        ));
    }
    mail.push_str("\r\nx\r\n");
    for level in (0..levels).rev() {
        mail.push_str(&format!("--b{level}--\r\n"));
    }
    mail.into_bytes()
}

fn has_left_out_parts(file: &[u8], options: &OpenOptions) -> bool {
    let made = Document::open_mail(file, options);
    tells_of(made, TranslationDefect::PartsLeftOut)
}

fn has_parts_too_deep(file: &[u8], options: &OpenOptions) -> bool {
    let made = Document::open_mail(file, options);
    tells_of(made, TranslationDefect::NestingTooDeep)
}

fn of_loose_files() -> Vec<Case> {
    vec![
        Case::lower(
            "formats.max_gzip_nesting",
            1,
            || wrapped(2),
            is_wrapped_too_deep,
        ),
        Case::higher(
            "formats.max_gzip_nesting",
            5,
            || wrapped(5),
            is_wrapped_too_deep,
        ),
        Case::lower(
            "formats.max_gunzipped_bytes",
            50,
            || wrapped(1),
            is_too_much_wrapped,
        ),
        Case::lower(
            "formats.max_prolog_bytes",
            5_000,
            || after_a_comment(6_000),
            is_nothing,
        ),
        Case::higher(
            "formats.max_prolog_bytes",
            2 << 20,
            || after_a_comment(1 << 20),
            is_nothing,
        ),
        Case::lower(
            "formats.max_prolog_bytes",
            5_000,
            || book_after_a_comment(6_000),
            has_no_picture,
        ),
        Case::higher(
            "formats.max_prolog_bytes",
            2 << 20,
            || book_after_a_comment(1 << 20),
            has_no_picture,
        ),
        Case::lower(
            "formats.max_text_characters",
            4,
            || b"Hello".to_vec(),
            is_too_long_a_text,
        ),
        Case::lower(
            "formats.max_markdown_nesting",
            3,
            || b"> > > > > deep".to_vec(),
            is_quoted_too_deep,
        ),
        Case::lower(
            "formats.max_markdown_reference_bytes",
            0,
            || referred_to(20, 90),
            has_spent_its_references,
        ),
        Case::higher(
            "formats.max_markdown_reference_bytes",
            1 << 20,
            || referred_to(10_000, 20),
            has_spent_its_references,
        ),
        Case::lower(
            "formats.max_mail_parts",
            2,
            || mail_of(3),
            has_left_out_parts,
        ),
        Case::higher(
            "formats.max_mail_parts",
            2_000,
            || mail_of(1_001),
            has_left_out_parts,
        ),
        Case::lower(
            "formats.max_mail_nesting",
            1,
            || mail_within(3),
            has_parts_too_deep,
        ),
    ]
}

pub fn cases() -> Vec<Case> {
    let mut cases = of_pictures();
    cases.extend(of_comics());
    cases.extend(of_fixed_documents());
    cases.extend(of_loose_files());
    cases
}
