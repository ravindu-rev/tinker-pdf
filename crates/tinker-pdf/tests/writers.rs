//! Every format through one writer ([`PageWriter`]): each comes out of it in the bytes that
//! its own call gives, for whichever pages are asked, and what it does not write it says by
//! name.
//!
//! [`own_call`] has the own call of each format, by the format's name: one that is
//! registered and is not there fails every test that goes through them all.

#![cfg_attr(
    not(feature = "full"),
    allow(
        dead_code,
        unused_imports,
        unused_variables,
        reason = "a build that leaves some of the parts out runs the tests of the others"
    )
)]

mod written_support;

use std::collections::BTreeSet;
use std::ops::Range;
use std::path::Path;

use tinker_pdf::split::Piece;
use tinker_pdf::write::{save, save_archival, NotArchival};
use tinker_pdf::{
    AccessibleHtmlError, ArchivalLevel, ArchivalPart, ArchivalProfile, Bitmap, DeviceSpace,
    Document, DocumentBuilder, ImageData, NetpbmKind, OutputError, OutputFormat, OutputOptions,
    OutputPart, OutputWarning, Page, PageWriter, PixelFormat, PwgError, PwgPage, PwgRaster,
    PwgSheetBack, PwgSides, PwgType, RenderOptions, Screening, SeparationOptions, TableFormat,
    TableWriter, TextClip, TextEncoding, TextFormat, TextRect, TextWriter, TraceWriter, WordBoxes,
    SRGB_PROFILE,
};
use written_support::{authored, rewritten};

/// A document that the repository commits.
fn committed(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata")
        .join(name);
    std::fs::read(path).expect("a committed document")
}

fn open(name: &str) -> Document {
    Document::open(committed(name)).expect("it opens")
}

/// A document of three pages, 60 points by 40, each in another colour with a picture on it,
/// and of nothing that keeps it from being a PDF/A.
fn drawn() -> Document {
    let mut builder = DocumentBuilder::new();
    let samples: Vec<u8> = (0..24).map(|sample| sample * 10).collect();
    let picture = ImageData::Rgb8 {
        width: 4,
        height: 2,
        data: &samples,
    };
    assert!(builder.add_image(b"Im1", &picture));
    for page in 0..3 {
        builder.add_page(60.0, 40.0, |own| {
            own.image(b"Im1", 30.0, 10.0, 24.0, 16.0);
            let width = 10 * (page + 1);
            let content = format!("0.{page} 0.7 0.2 rg 4 6 {width} 24 re f");
            own.raw(content.as_bytes());
        });
    }
    authored("the drawn document", builder.finish())
}

/// Options that make few pixels of a page, and are otherwise the defaults.
fn small() -> OutputOptions {
    let mut options = OutputOptions::default();
    options.render.scale = 0.25;
    options.pwg.cross_feed_resolution = 18;
    options.pwg.feed_resolution = 18;
    options
}

/// Options of every call that are none of its defaults.
fn others() -> OutputOptions {
    let mut options = small();
    options.render.scale = 0.3;
    options.render.format = PixelFormat::Rgba8;
    options.render.transparent = true;
    options.screening = Screening::ErrorDiffusion;
    options.svg.annotations = false;
    options.svg.raster_scale = 0.5;
    options.text.clip = TextClip::Rectangle(TextRect::new(0.0, 0.0, 400.0, 500.0));
    options.writer.unmerged_spans = true;
    options.writer.image_blocks = true;
    options.layout.encoding = TextEncoding::Utf16Le;
    options.export.inference.hide_structure = true;
    options.export.pages = Some(7..9);
    options.chunks.budget = 40;
    options.tables.hide_structure = true;
    options.words.resolution = 150.0;
    options.accessible_html.figure_dpi = 50.0;
    options.trace.parameters = !options.trace.parameters;
    options.trace.annotations = !options.trace.annotations;
    options.pwg = PwgPage::new(PwgType::from_keyword("cmyk_8").expect("a type"), 24);
    options.save.write.object_streams = true;
    options.save.write.compress = true;
    options
}

/// The run that `pages` are, which follow on one another.
fn run(pages: &[u32]) -> Range<u32> {
    let run = pages[0]..pages[0] + pages.len() as u32;
    assert!(run.clone().eq(pages.iter().copied()), "{pages:?}");
    run
}

/// The files that the format called `name` is of `pages`, by its own call, and what that
/// says where there is none.
fn own_call(
    name: &str,
    document: &Document,
    pages: &[u32],
    with: &OutputOptions,
) -> Result<Vec<Vec<u8>>, OutputError> {
    let own: Vec<Page> = pages
        .iter()
        .map(|page| document.page(*page).expect("a page"))
        .collect();
    let each = |write: &dyn Fn(&Page) -> Option<Vec<u8>>| -> Vec<Vec<u8>> {
        own.iter().map(|page| write(page).expect(name)).collect()
    };
    let picture = |render: RenderOptions, write: fn(&Bitmap) -> Option<Vec<u8>>| {
        each(&|page| write(&page.render(&render)))
    };
    let asked = || with.render.clone();
    let structured = |format| {
        let mut writer = TextWriter::with_options(format, with.writer);
        for page in &own {
            let (frame, text) = (page.text_frame(), page.text_with(&with.text));
            writer.page_with_images(&frame, &text, &page.image_blocks());
        }
        vec![writer.finish().into_bytes()]
    };
    let tables = |format| {
        let mut writer = TableWriter::new(format);
        for page in document.tables(run(pages), &with.tables) {
            writer.page(&page);
        }
        vec![writer.finish().into_bytes()]
    };
    let export = || {
        let mut options = with.export.clone();
        options.pages = Some(run(pages));
        document.export(&options)
    };
    let words = |write: fn(&WordBoxes) -> String| {
        let mut all = document.word_boxes(&with.words);
        all.pages = own
            .iter()
            .map(|page| page.word_boxes(&with.words))
            .collect();
        vec![write(&all).into_bytes()]
    };
    let is_the_whole = own.len() == document.page_count() as usize;
    Ok(match name {
        "png" => picture(asked(), Bitmap::to_png),
        "pbm" => each(&|page| page.render_bilevel(&with.render, with.screening).to_pbm()),
        "pgm" => {
            let mut grey = asked();
            grey.format = PixelFormat::Gray8;
            picture(grey, |own| own.to_netpbm(NetpbmKind::Pgm))
        }
        "ppm" => picture(asked(), |own| own.to_netpbm(NetpbmKind::Ppm)),
        "pam" => picture(asked(), |own| own.to_netpbm(NetpbmKind::Pam)),
        "pkm" => {
            let mut ink = asked();
            (ink.format, ink.allow_cmyk) = (PixelFormat::CmykA8, true);
            each(&|page| page.render(&ink).to_netpbm(NetpbmKind::Pkm(with.screening)))
        }
        "pwg" => {
            let mut stream = PwgRaster::new(with.total_pages);
            let mut render = asked();
            render.scale = f64::from(with.pwg.cross_feed_resolution) / 72.0;
            render.format = with.pwg.samples.pixel_format().expect("a render has them");
            render.allow_cmyk = render.format == PixelFormat::CmykA8;
            for page in &own {
                stream.add(&page.render(&render), &with.pwg)?;
            }
            vec![stream.finish()?]
        }
        "svg" => each(&|page| Some(page.to_svg(&with.svg).markup.into_bytes())),
        "trace" => {
            let mut writer = TraceWriter::new(with.trace.clone(), Vec::new());
            for page in &own {
                writer.page(page).expect("bytes in memory");
            }
            vec![writer.finish().expect("bytes in memory")]
        }
        "command-stream" => each(&|page| Some(page.command_stream())),
        "text" => {
            let texts = own.iter().map(|page| page.text_with(&with.text));
            let text: String = texts.map(|text| text.plain_text()).collect();
            vec![text.into_bytes()]
        }
        "text-json" => structured(TextFormat::Json),
        "text-xml" => structured(TextFormat::Xml),
        "text-html" => structured(TextFormat::Html),
        "layout-text" => vec![document.layout_text(run(pages), &with.layout).bytes],
        "markdown" => vec![export().markdown().into_bytes()],
        "chunks" => vec![export().chunks(&with.chunks).to_json().into_bytes()],
        "accessible-html" if !is_the_whole => return Err(OutputError::NotTheWhole),
        "accessible-html" => {
            let html = document.accessible_html(&with.accessible_html)?;
            vec![html.markup.into_bytes()]
        }
        "tables-csv" => tables(TableFormat::Csv),
        "tables-json" => tables(TableFormat::Json),
        "tables-markdown" => tables(TableFormat::Markdown),
        "tables-html" => tables(TableFormat::Html),
        "tsv" => words(WordBoxes::tsv),
        "bbox-html" => words(WordBoxes::bbox_html),
        "hocr" => words(WordBoxes::hocr),
        "alto" => words(|all| all.alto().expect("it has a page")),
        "page-xml" => {
            let all = document.word_boxes(&with.words).page_xml();
            let own = pages.iter().map(|page| all[*page as usize].clone());
            own.map(String::into_bytes).collect()
        }
        "pdf" => {
            let mut editor = document.editor();
            vec![match &with.archival {
                Some(profile) => save_archival(&mut editor, &with.save, profile)?.bytes,
                None if is_the_whole => save(&mut editor, &with.save).bytes,
                None => {
                    let (name, pages) = (String::new(), pages.to_vec());
                    let saved = Piece { name, pages }.save(document, &with.save);
                    saved.expect("a piece").bytes
                }
            }]
        }
        _ => panic!("{name} is a format, and has no own call here"),
    })
}

/// The files that the one writer makes of `pages`, what was said of them on the way, and
/// what it said where it did not write.
fn through(
    name: &str,
    document: &Document,
    pages: &[u32],
    with: &OutputOptions,
) -> Result<(Vec<Vec<u8>>, Vec<OutputWarning>), OutputError> {
    let mut writer = PageWriter::new(document, name, with)?;
    let format = writer.format();
    assert_eq!(Some(&format), OutputFormat::named(name).as_ref());
    let mut files: Vec<Vec<u8>> = Vec::new();
    let mut warnings = Vec::new();
    let mut put = |part: OutputPart| {
        let file = part.file as usize;
        files.resize(files.len().max(file + 1), Vec::new());
        files[file].extend(part.bytes);
        warnings.extend(part.warnings);
    };
    for (at, page) in pages.iter().enumerate() {
        let part = writer.page(*page)?;
        assert_eq!(part.file as usize, if format.is_paged { at } else { 0 });
        put(part);
    }
    let rest = writer.finish()?;
    if format.is_paged {
        assert_eq!(rest, OutputPart::default(), "{name}");
    } else {
        put(rest);
    }
    Ok((files, warnings))
}

fn files(name: &str, document: &Document, pages: &[u32], with: &OutputOptions) -> Vec<Vec<u8>> {
    through(name, document, pages, with).expect(name).0
}

/// The exit of FO-17.1: each format that is registered comes out of the one writer in the
/// bytes that its own call gives, under the defaults and under other options, which come
/// out otherwise; or is refused as that refuses it. None of them is refused everywhere.
#[cfg(feature = "full")]
#[test]
fn each_format_writes_what_its_own_call_does() {
    let documents = [
        ("annotations.pdf", open("annotations.pdf")),
        ("book.epub", open("formats/book.epub")),
        ("pages.xps", open("formats/pages.xps")),
        ("page.html", open("formats/page.html")),
        ("the drawn document", drawn()),
    ];
    let (mut written, mut heard) = (BTreeSet::new(), BTreeSet::new());
    let formats = OutputFormat::all();
    for (label, document) in &documents {
        let pages: Vec<u32> = (0..document.page_count()).collect();
        for format in &formats {
            let name = format.name.as_str();
            let under = |options: &OutputOptions| {
                let own = own_call(name, document, &pages, options);
                let one = through(name, document, &pages, options).map(|(files, _)| files);
                assert_eq!(one, own, "{name} of {label}");
                own
            };
            let (small, others) = (under(&small()), under(&others()));
            if small.is_ok() {
                written.insert(name.to_owned());
            }
            if small != others {
                heard.insert(name.to_owned());
            }
        }
    }
    let mut names: BTreeSet<String> = formats.into_iter().map(|own| own.name).collect();
    assert_eq!(written, names);
    // What a page's calls are has no options.
    names.remove("command-stream");
    assert_eq!(heard, names);
}

/// The pages are those that are asked for: some of them, in another order or again. Those
/// that follow on one another are read together, as a call that takes a run of them reads
/// it.
#[test]
fn the_pages_are_those_that_are_asked_for() {
    let document = drawn();
    let with = small();
    for format in OutputFormat::all() {
        let name = format.name.as_str();
        let expected = own_call(name, &document, &[1, 2], &with);
        let own = through(name, &document, &[1, 2], &with).map(|(files, _)| files);
        assert_eq!(own, expected, "{name}");
        if format.is_paged {
            let expected = own_call(name, &document, &[2, 0, 2], &with).expect(name);
            assert_eq!(files(name, &document, &[2, 0, 2], &with), expected);
        }
    }
    let of_text = Document::open(of_a_long_table()).expect("it opens");
    for name in ["pwg", "trace", "text", "text-json", "text-xml", "text-html"] {
        let expected = own_call(name, &of_text, &[1, 0, 1], &with).expect(name);
        let own = files(name, &of_text, &[1, 0, 1], &with);
        assert_eq!(own, expected, "{name}");
    }

    // A PDF of other pages than all of them, in their order, is a document of those alone.
    let own = files("pdf", &document, &[2, 0], &with);
    let has = |content: &str| {
        let mut places = own[0].windows(content.len());
        places.any(|place| place == content.as_bytes())
    };
    assert!(has("0.2 0.7 0.2 rg") && has("0.0 0.7 0.2 rg"));
    assert!(!has("0.1 0.7 0.2 rg"), "the page that nobody asked for");
    let own = rewritten("of two pages", document.cos().bytes(), own[0].as_slice());
    assert_eq!(own.page_count(), 2);
    let colour = |document: &Document, page: u32| {
        let page = document.page(page).expect("a page");
        page.render(&RenderOptions::default()).data
    };
    assert_eq!(colour(&own, 0), colour(&document, 2));
    assert_eq!(colour(&own, 1), colour(&document, 0));
}

/// Of the formats that are written of all the pages together, each run of pages that follow
/// on one another is read as one.
#[test]
fn a_run_of_pages_is_read_as_one() {
    let document = Document::open(of_a_long_table()).expect("it opens");
    let with = OutputOptions::default();
    let csv = |pages: &[u32]| {
        let files = files("tables-csv", &document, pages, &with);
        String::from_utf8(files[0].clone()).expect("a text")
    };
    let whole = csv(&[0, 1]);
    assert!(whole.starts_with("# pages 1-2, table 1"), "{whole}");
    let apart = csv(&[1, 0]);
    assert!(apart.starts_with("# page 2, table 1"), "{apart}");
    assert!(apart.contains("\r\n# page 1, table 1"), "{apart}");

    let markdown = |pages: &[u32]| {
        let files = files("markdown", &document, pages, &with);
        String::from_utf8(files[0].clone()).expect("a text")
    };
    let (first, second) = (markdown(&[0]), markdown(&[1]));
    assert_eq!(markdown(&[1, 0]), format!("{second}\n{first}"));
    let chunks = files("chunks", &document, &[1, 0], &with);
    let chunks = String::from_utf8(chunks[0].clone()).expect("a text");
    let (second, first) = (chunks.find("Alan"), chunks.find("Ada"));
    assert!(second.is_some() && second < first, "{chunks}");

    let laid = files("layout-text", &document, &[1, 0, 1], &with);
    let ranges = [1..2, 0..2];
    let expected = document.layout_text_ranges(&ranges, &with.layout);
    assert_eq!(laid, [expected.bytes]);
}

/// Two pages with one ruled table that goes on from the first to the second, and a link on
/// the first that is round no text.
fn of_a_long_table() -> Vec<u8> {
    let sheet = |words: [[&str; 2]; 2], y: i32| {
        let mut content = String::new();
        for line in 0..3 {
            let at = y + line * 20;
            content.push_str(&format!("20 {at} m 180 {at} l S\n"));
        }
        for column in 0..3 {
            let at = 20 + column * 80;
            content.push_str(&format!("{at} {y} m {at} {} l S\n", y + 40));
        }
        for (row, words) in (0..).zip(words) {
            for (column, word) in (0..).zip(words) {
                let (x, y) = (26 + column * 80, y + 26 - row * 20);
                content.push_str(&format!("BT /F1 10 Tf {x} {y} Td ({word}) Tj ET\n"));
            }
        }
        content
    };
    let pages = [
        sheet([["name", "age"], ["Ada", "36"]], 0),
        sheet([["Alan", "41"], ["Ren\\351", "85"]], 160),
    ];
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /MediaBox [0 0 200 200] \
         /Resources << /Font << /F1 7 0 R >> >> >>"
            .to_owned(),
    ];
    let link = "/Annots [<< /Type /Annot /Subtype /Link /Rect [90 100 110 110] \
                /A << /S /URI /URI (https://example.org/) >> >>]";
    for (content, more) in [(5, link), (6, "")] {
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /Contents {content} 0 R {more} >>"
        ));
    }
    for content in pages {
        let length = content.len();
        objects.push(format!(
            "<< /Length {length} >>\nstream\n{content}\nendstream"
        ));
    }
    objects.push("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned());
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut places = Vec::new();
    for (number, object) in (1..).zip(&objects) {
        places.push(out.len());
        out.extend_from_slice(format!("{number} 0 obj\n{object}\nendobj\n").as_bytes());
    }
    let start = out.len();
    let size = objects.len() + 1;
    out.extend_from_slice(format!("xref\n0 {size}\n0000000000 65535 f \n").as_bytes());
    for place in places {
        out.extend_from_slice(format!("{place:010} 00000 n \n").as_bytes());
    }
    let trailer = format!("trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n");
    out.extend_from_slice(trailer.as_bytes());
    out
}

/// A format is asked for by its name, in capitals or not, and no two have one name.
#[test]
fn a_format_is_known_by_its_name() {
    let formats = OutputFormat::all();
    let names: BTreeSet<&str> = formats.iter().map(|own| own.name.as_str()).collect();
    assert_eq!(names.len(), formats.len());
    for format in &formats {
        let plain = |text: &str| {
            let is_plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
            !text.is_empty() && text.chars().all(is_plain)
        };
        assert!(
            plain(&format.name) && plain(&format.extension),
            "{format:?}"
        );
        assert_eq!(format.media_type.split('/').count(), 2, "{format:?}");
        let capitals = format.name.to_ascii_uppercase();
        assert_eq!(OutputFormat::named(&capitals).as_ref(), Some(format));
    }
    let is_paged = |name: &str| OutputFormat::named(name).expect(name).is_paged;
    assert!(is_paged("png") && is_paged("svg") && !is_paged("text") && !is_paged("pdf"));

    assert_eq!(OutputFormat::named("pgn"), None);
    let none = PageWriter::new(&drawn(), "pgn", &OutputOptions::default());
    let none = none.map(|_| ()).expect_err("no format is called so");
    let name = "pgn".to_owned();
    assert_eq!(none, OutputError::UnknownFormat { name });
    assert_eq!(none.to_string(), "no format is called \"pgn\"");
}

/// A page that is refused leaves the file as it would be without it.
#[test]
fn a_page_that_is_refused_changes_nothing() {
    let document = drawn();
    let with = small();
    for format in OutputFormat::all() {
        let name = format.name.as_str();
        let mut writer = PageWriter::new(&document, name, &with).expect(name);
        let mut own = Vec::new();
        for page in [0, 3, 1, u32::MAX, 2] {
            match writer.page(page) {
                Ok(part) => own.push(part),
                Err(refused) => assert_eq!(refused, OutputError::NoSuchPage { page }),
            }
        }
        own.extend(writer.finish());
        let mut writer = PageWriter::new(&document, name, &with).expect(name);
        let mut expected: Vec<OutputPart> = (0..3)
            .map(|page| writer.page(page).expect("a page"))
            .collect();
        expected.extend(writer.finish());
        assert_eq!(own, expected, "{name}");
    }
}

/// What a format is not written of is said by name.
#[test]
fn what_is_not_written_is_said_by_name() {
    let document = drawn();
    let with = small();
    let refused = |name: &str, document: &Document, pages: &[u32], with: &OutputOptions| {
        through(name, document, pages, with).expect_err(name)
    };
    let none = refused("png", &document, &[3], &with);
    assert_eq!(none, OutputError::NoSuchPage { page: 3 });
    assert_eq!(none.to_string(), "the document has no page 4");
    for name in ["pdf", "alto"] {
        assert_eq!(refused(name, &document, &[], &with), OutputError::NoPages);
    }
    // The pages of these are told from one another by their numbers.
    for name in ["hocr", "alto"] {
        let twice = refused(name, &document, &[1, 0, 1], &with);
        assert_eq!(twice, OutputError::PageAgain { page: 1 }, "{name}");
    }

    let not_tagged = OutputError::AccessibleHtml(AccessibleHtmlError::NotTagged);
    let own = refused("accessible-html", &document, &[0, 1, 2], &with);
    assert_eq!(own, not_tagged);
    #[cfg(feature = "epub")]
    let tagged = open("formats/book.epub");
    #[cfg(feature = "epub")]
    for pages in [&[0][..], &[1, 0], &[0, 1, 1]] {
        let own = refused("accessible-html", &tagged, pages, &with);
        assert_eq!(own, OutputError::NotTheWhole, "{pages:?}");
    }

    // A picture of nothing is none.
    let mut nothing = small();
    nothing.render.region = Some(tinker_pdf::PixelRegion::new(900, 900, 4, 4));
    for name in ["png", "pbm", "ppm"] {
        let own = refused(name, &document, &[1], &nothing);
        assert_eq!(own, OutputError::NotAPicture { page: 1 }, "{name}");
    }
}

/// What a call says of what it wrote comes through, with the page or at the end.
#[test]
fn what_is_said_of_an_output_comes_through() {
    let document = open("annotations.pdf");
    let pages = [0, 1];
    let mut with = small();
    let said = |name: &str, with: &OutputOptions| {
        let own = through(name, &document, &pages, with);
        own.expect(name).1
    };

    // The face of its text is not in the file.
    let render: Vec<OutputWarning> = pages
        .iter()
        .flat_map(|page| {
            let page = document.page(*page).expect("a page");
            page.render(&with.render).warnings
        })
        .map(OutputWarning::Render)
        .collect();
    assert_eq!(said("png", &with), render);
    let svg: Vec<OutputWarning> = pages
        .iter()
        .flat_map(|page| {
            let page = document.page(*page).expect("a page");
            page.to_svg(&with.svg).warnings
        })
        .map(OutputWarning::Svg)
        .collect();
    assert_eq!(said("svg", &with), svg);
    // A link round no text, and a layout text in an encoding that lacks a letter of it.
    let of_text = Document::open(of_a_long_table()).expect("it opens");
    let export = of_text.export(&with.export).warnings;
    assert!(!export.is_empty(), "there is a link round no text");
    let export: Vec<OutputWarning> = export.into_iter().map(OutputWarning::Export).collect();
    let own = through("markdown", &of_text, &pages, &with).expect("a text");
    assert_eq!(own.1, export);

    with.layout.encoding = TextEncoding::for_label("ibm866").expect("an encoding");
    let laid = of_text.layout_text(0..2, &with.layout);
    let (transliterated, unencodable) = (laid.transliterated, laid.unencodable);
    assert_eq!(transliterated + unencodable, 1);
    let own = through("layout-text", &of_text, &pages, &with).expect("a text");
    let lacking = OutputWarning::Encoding {
        transliterated,
        unencodable,
    };
    assert_eq!(own, (vec![laid.bytes], vec![lacking]));

    // What a save did, and the bytes in one place alone.
    let mut writer = PageWriter::new(&document, "pdf", &with).expect("a format");
    for page in pages {
        assert_eq!(writer.page(page), Ok(OutputPart::default()));
    }
    let part = writer.finish().expect("a document");
    let mut expected = save(&mut document.editor(), &with.save);
    assert_eq!(part.bytes, std::mem::take(&mut expected.bytes));
    assert_eq!(part.saved, Some(expected));
}

/// A `pdf` is a PDF/A where one is asked for, of all the pages and of some, or is not
/// written.
#[test]
fn a_document_is_an_archival_one_where_it_is_asked_for() {
    let mut with = small();
    with.archival = Some(ArchivalProfile {
        part: ArchivalPart::Two,
        level: Some(ArchivalLevel::B),
        destination_profile: SRGB_PROFILE.to_vec(),
        destination_space: DeviceSpace::Rgb,
        output_condition: "sRGB IEC 61966-2-1".to_owned(),
        language: None,
    });
    let document = drawn();
    let own = files("pdf", &document, &[0, 1, 2], &with);
    assert_eq!(own_call("pdf", &document, &[0, 1, 2], &with), Ok(own));
    let part = files("pdf", &document, &[2], &with);
    let part = authored("a piece that is a PDF/A", part[0].as_slice());
    assert_eq!(part.page_count(), 1);
    let verdict = part.validate_pdfa();
    assert!(verdict.flavour.is_some() && verdict.found_nothing());

    // The face of its text is not in the file.
    let refused = through("pdf", &open("annotations.pdf"), &[0, 1], &with);
    let refused = refused.expect_err("it is no PDF/A");
    let OutputError::NotArchival(NotArchival { refusals, .. }) = &refused else {
        panic!("{refused}");
    };
    assert!(!refusals.is_empty());
    assert!(std::error::Error::source(&refused).is_some());
}

/// A page of PWG Raster is drawn as its header says: one bit by the screening that it says
/// and as the page is drawn, the plates of a device, at the resolution that it says, every
/// second page as the back of a sheet where there are two sides, and all of them with the
/// number of pages where that is known.
#[test]
fn a_page_of_pwg_raster_is_what_its_header_says() {
    let document = open("annotations.pdf");
    let pages: Vec<Page> = (0..2)
        .map(|page| document.page(page).expect("one"))
        .collect();
    let mut with = small();
    with.total_pages = 2;
    let mut render = with.render.clone();
    render.scale = 0.5;

    with.pwg = PwgPage::new(PwgType::from_keyword("black_1").expect("a type"), 36);
    with.pwg.screening = Screening::ErrorDiffusion;
    let mut stream = PwgRaster::new(2);
    for page in &pages {
        let bits = page.render_bilevel(&render, Screening::ErrorDiffusion);
        stream.add_bilevel(&bits, &with.pwg).expect("a page");
    }
    let expected = stream.finish().expect("a stream");
    assert_eq!(files("pwg", &document, &[0, 1], &with), [expected]);

    with.pwg = PwgPage::new(PwgType::from_keyword("device4_8").expect("a type"), 36);
    with.pwg.sides = PwgSides::TwoSidedLongEdge;
    with.pwg.back = Some(PwgSheetBack::Rotated);
    let mut stream = PwgRaster::new(2);
    let mut front = with.pwg.clone();
    front.back = None;
    for (page, says) in pages.iter().zip([&front, &with.pwg]) {
        let plates = page.separations(&SeparationOptions {
            render: render.clone(),
            ..SeparationOptions::default()
        });
        stream.add_separations(&plates, says).expect("a page");
    }
    let expected = stream.finish().expect("a stream");
    assert_eq!(files("pwg", &document, &[0, 1], &with), [expected]);

    // One page of the two that the headers say.
    let short = through("pwg", &document, &[0], &with).expect_err("one is missing");
    let (stated, written) = (2, 1);
    assert_eq!(short, OutputError::Pwg(PwgError::Pages { stated, written }));

    // Colorants that the page has no plates of, and no square pixels.
    with.pwg.samples = PwgType::from_keyword("device9_8").expect("a type");
    let none = through("pwg", &document, &[0, 1], &with).expect_err("it has four");
    let samples = with.pwg.samples;
    assert_eq!(none, OutputError::Pwg(PwgError::Samples(samples)));
    with.pwg.feed_resolution = 72;
    let (cross_feed, feed) = (36, 72);
    let none = through("pwg", &document, &[0, 1], &with).expect_err("they are not square");
    assert_eq!(none, OutputError::Resolutions { cross_feed, feed });
}

/// A writer may be handed from one thread to another, and be shared by them.
#[test]
fn a_writer_goes_to_another_thread() {
    fn shared<T: Send + Sync>() {}
    shared::<PageWriter>();
    let document = drawn();
    let with = small();
    let mut writer = PageWriter::new(&document, "text-json", &with).expect("a format");
    let first = writer.page(0).expect("a page").bytes;
    let other = std::thread::spawn(move || {
        let second = writer.page(1).expect("a page").bytes;
        [second, writer.finish().expect("an end").bytes].concat()
    });
    let own = [first, other.join().expect("it ends")].concat();
    let expected = own_call("text-json", &document, &[0, 1], &with);
    assert_eq!(Ok(vec![own]), expected);
}
