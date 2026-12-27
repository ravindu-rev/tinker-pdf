//! Pages of a document written in any format that there is
//! (`docs/features/writing.md`, "Every format through one writer").
//!
//! Each output has a call of its own, with options of its own, and hands back what suits
//! it: a file for each page, a stream that is ended, a text of all the pages. Whoever
//! offers a choice of formats would have to know every one. [`PageWriter`] knows them by
//! their names and drives each in the same way: it is given the pages that are wanted, in
//! the order they are wanted in, and hands over bytes and which file they go to the end
//! of. The bytes are those of the format's own call.
//!
//! # The table
//!
//! A format is a line of [`FORMATS`]: what it is called, what its files are, and what makes
//! them ([`Made`]). One that is written from the picture of a page is that line alone, with
//! a field of [`OutputOptions`] where its call has options.

use std::collections::BTreeSet;
use std::ops::Range;

use tinker_pdf_content::{TextWarning, TextWriter, WriterOptions};

use crate::export::{ChunkOptions, Export, ExportOptions, ExportWarning};
use crate::split::{alone, Piece};
use crate::write::{self, NotArchival, SaveOptions, Saved};
use crate::{
    AccessibleHtmlError, AccessibleHtmlOptions, AccessibleHtmlWarning, ArchivalProfile, Bitmap,
    Document, DocumentEditor, LayoutOptions, LayoutWarning, NetpbmKind, Page, PixelFormat,
    PwgColorSpace, PwgError, PwgPage, PwgRaster, PwgType, RenderOptions, RenderWarning, Screening,
    SeparationOptions, SvgOptions, SvgWarning, TableFormat, TableOptions, TableWarning,
    TableWriter, TextFormat, TextOptions, TraceOptions, TraceWriter, WordBoxOptions, WordBoxes,
};

/// A format that pages of a document are written in ([`PageWriter::new`]).
///
/// The formats that a program offers, by what their files are called:
///
/// ```
/// use tinker_pdf::OutputFormat;
///
/// let svg = OutputFormat::named("SVG").ok_or("there is none of that name")?;
/// assert_eq!((svg.extension.as_str(), svg.media_type.as_str()), ("svg", "image/svg+xml"));
/// assert!(svg.is_paged);
/// // Those that all the pages of a document are one file in.
/// let whole = OutputFormat::all().into_iter().filter(|one| !one.is_paged);
/// assert!(whole.into_iter().any(|one| one.name == "text-json"));
/// # Ok::<(), &str>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct OutputFormat {
    /// What it is asked for by: `png`, `svg`, `text-json`.
    pub name: String,
    /// The extension of its files, without a point.
    pub extension: String,
    /// The media type of its files (RFC 6838).
    pub media_type: String,
    /// Whether each page is a file of its own. Where it is not, all of them are one.
    pub is_paged: bool,
}

impl OutputFormat {
    /// Every format there is.
    #[must_use]
    pub fn all() -> Vec<OutputFormat> {
        FORMATS.iter().map(Format::described).collect()
    }

    /// The format called `name`, in capitals or not; `None` where none is.
    #[must_use]
    pub fn named(name: &str) -> Option<OutputFormat> {
        Format::named(name).map(Format::described)
    }
}

/// What the formats are written with: the options of the call that each one has.
///
/// The pages are those that [`PageWriter::page`] is given, whatever an option says of
/// pages.
///
/// ```
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F1", 12.0, 20.0, 170.0, "Rates");
/// #     page.text(b"F1", 12.0, 20.0, 150.0, "Water is 31.20.");
/// # });
/// # let document = tinker_pdf::Document::open(builder.finish())?;
/// use tinker_pdf::{OutputOptions, PageWriter, RenderOptions};
///
/// // Pictures of twice the size, whichever of the formats is asked for.
/// let mut options = OutputOptions::default();
/// options.render = RenderOptions::at_dpi(144.0);
/// let part = PageWriter::new(&document, "png", &options)?.page(0)?;
/// // The width stands in the header of a PNG, after its signature and the chunk's name.
/// assert_eq!(part.bytes[16..20], 600u32.to_be_bytes());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct OutputOptions {
    /// How a page is drawn for a format of pictures, its [`RenderOptions::scale`] being
    /// their resolution. A format that has samples of one kind has its page drawn in
    /// them, whatever [`RenderOptions::format`] says: grey for `pgm`, ink for `pkm`.
    pub render: RenderOptions,
    /// How a page becomes a picture of one bit a sample, for `pbm` and `pkm`.
    pub screening: Screening,
    /// For `svg`.
    pub svg: SvgOptions,
    /// How the text of a page is read, for `text`, `text-json`, `text-xml` and `text-html`.
    pub text: TextOptions,
    /// How it is written, for the three of those that have its structure.
    pub writer: WriterOptions,
    /// For `layout-text`.
    pub layout: LayoutOptions,
    /// How the document is read for `markdown` and `chunks`.
    pub export: ExportOptions,
    /// How that is cut, for `chunks`: into 2 000 characters each by default.
    pub chunks: ChunkOptions,
    /// For the formats of tables.
    pub tables: TableOptions,
    /// For `tsv`, `bbox-html`, `hocr`, `alto` and `page-xml`.
    pub words: WordBoxOptions,
    /// For `accessible-html`.
    pub accessible_html: AccessibleHtmlOptions,
    /// For `trace`.
    pub trace: TraceOptions,
    /// What the header of each page of a `pwg` says, by default that its samples are
    /// `srgb_8` at 300 pixels an inch. The page is drawn at that resolution and in those
    /// samples, and otherwise as [`OutputOptions::render`] has it. What
    /// [`PwgPage::back`] says is said of every second page, which is the back of a sheet
    /// where [`PwgPage::sides`] is two of them.
    pub pwg: PwgPage,
    /// How many pages are going to be written, which a `pwg` says of itself from its first
    /// page on ([`PwgRaster::new`]) and is refused at its end for another number of: 0
    /// where that is not known, as by default.
    pub total_pages: u32,
    /// For `pdf`. Where the pages are not all that the document has, in their order, a
    /// document of them alone is written, as [`Piece::save`] writes one. Whether a save
    /// takes the encryption off a document is for [`DocumentEditor::check_save`] to say.
    pub save: SaveOptions,
    /// The PDF/A that a `pdf` is to be, and none by default: one that cannot be it is not
    /// written ([`write::save_archival`]).
    pub archival: Option<ArchivalProfile>,
}

impl Default for OutputOptions {
    fn default() -> Self {
        let samples = PwgType {
            color_space: PwgColorSpace::Srgb,
            bits_per_color: 8,
        };
        OutputOptions {
            render: RenderOptions::default(),
            screening: Screening::OrderedDither,
            svg: SvgOptions::default(),
            text: TextOptions::default(),
            writer: WriterOptions::default(),
            layout: LayoutOptions::default(),
            export: ExportOptions::default(),
            chunks: ChunkOptions { budget: 2_000 },
            tables: TableOptions::default(),
            words: WordBoxOptions::default(),
            accessible_html: AccessibleHtmlOptions::default(),
            trace: TraceOptions::default(),
            pwg: PwgPage::new(samples, 300),
            total_pages: 0,
            save: SaveOptions::default(),
            archival: None,
        }
    }
}

/// What a page adds to the files that a [`PageWriter`] writes, or their end does.
///
/// What a page is by itself, in a format that has a file for each:
///
/// ```
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F1", 12.0, 20.0, 170.0, "Rates");
/// #     page.text(b"F1", 12.0, 20.0, 150.0, "Water is 31.20.");
/// # });
/// # let document = tinker_pdf::Document::open(builder.finish())?;
/// use tinker_pdf::{OutputOptions, OutputPart, PageWriter};
///
/// let mut writer = PageWriter::new(&document, "svg", &OutputOptions::default())?;
/// let part: OutputPart = writer.page(0)?;
/// assert_eq!(part.file, 0);
/// assert!(String::from_utf8(part.bytes)?.contains("<svg"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
#[must_use]
pub struct OutputPart {
    /// Which file it goes to the end of, from 0. Where each page is a file of its own that
    /// is how many were written before it, and 0 where all of them are one.
    pub file: u32,
    /// What goes there. It may be nothing: a format that is written once every page is
    /// known has all of it at its end.
    pub bytes: Vec<u8>,
    /// What writing it had to tolerate, or left out, as the format's own call says it.
    pub warnings: Vec<OutputWarning>,
    /// What the save of a `pdf` says that it did. Its bytes are the part's, and it has none.
    pub saved: Option<Saved>,
}

/// What an [`OutputPart`] is without, or was written with a repair (ruling 10).
///
/// A page without tags in a document that has some is read by its look, and
/// that is said:
///
/// ```
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.tagged_with(&tinker_pdf::Tag::new(b"H1"), |page| {
/// #         page.text(b"F1", 20.0, 20.0, 150.0, "Rates");
/// #     });
/// # });
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F1", 12.0, 20.0, 170.0, "Water is 31.20 a year.");
/// # });
/// # let document = tinker_pdf::Document::open(builder.finish())?;
/// use tinker_pdf::{ExportWarning, OutputOptions, OutputWarning, PageWriter};
///
/// let mut writer = PageWriter::new(&document, "markdown", &OutputOptions::default())?;
/// let mut warnings = writer.page(0)?.warnings;
/// warnings.extend(writer.page(1)?.warnings);
/// warnings.extend(writer.finish()?.warnings);
/// let untagged = OutputWarning::Export(ExportWarning::Untagged { page: 1 });
/// assert!(warnings.contains(&untagged));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum OutputWarning {
    /// Of the picture of the page.
    Render(RenderWarning),
    /// Of its SVG.
    Svg(SvgWarning),
    /// Of its text.
    Text(TextWarning),
    /// Of a `layout-text`.
    Layout(LayoutWarning),
    /// A `layout-text` is in an encoding that lacks some of its characters.
    ///
    /// Remedy: ask for UTF-8, which has them all, in [`OutputOptions::layout`].
    Encoding {
        /// How many were written as others that stand for them.
        transliterated: usize,
        /// How many were written as `?`.
        unencodable: usize,
    },
    /// Of what the pages say, in a `markdown` or in `chunks`.
    Export(ExportWarning),
    /// Of the tables that begin on a page.
    Tables {
        /// The page, from 0.
        page: u32,
        /// What is said of them.
        warning: TableWarning,
    },
    /// Of an `accessible-html`.
    AccessibleHtml(AccessibleHtmlWarning),
}

/// Why a [`PageWriter`] did not write. What it wrote before stands, and the next page may
/// be written.
///
/// ```
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F1", 12.0, 20.0, 170.0, "Rates");
/// #     page.text(b"F1", 12.0, 20.0, 150.0, "Water is 31.20.");
/// # });
/// # let document = tinker_pdf::Document::open(builder.finish())?;
/// use tinker_pdf::{OutputError, OutputOptions, PageWriter};
///
/// let why = PageWriter::new(&document, "docx", &OutputOptions::default()).err();
/// assert_eq!(why, Some(OutputError::UnknownFormat { name: "docx".to_owned() }));
/// let mut writer = PageWriter::new(&document, "svg", &OutputOptions::default())?;
/// assert_eq!(writer.page(7).err(), Some(OutputError::NoSuchPage { page: 7 }));
/// // The writer goes on with the pages that there are.
/// assert!(writer.page(0).is_ok());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum OutputError {
    /// No format is called so ([`OutputFormat::all`]).
    ///
    /// Remedy: ask for one of those that [`OutputFormat::all`] lists.
    UnknownFormat {
        /// The name that was asked for.
        name: String,
    },
    /// The document has no such page.
    ///
    /// Remedy: ask for pages below [`Document::page_count`].
    NoSuchPage {
        /// The page, from 0.
        page: u32,
    },
    /// The page is no picture that the format has.
    ///
    /// Remedy: draw the page smaller ([`RenderOptions::scale`]), or ask for `png`.
    NotAPicture {
        /// The page, from 0.
        page: u32,
    },
    /// The page was written before, and each page of the file is told from the others by
    /// its number in the document.
    ///
    /// Remedy: write each page once, or in a second file.
    PageAgain {
        /// The page, from 0.
        page: u32,
    },
    /// No page was written, and a file of the format has one.
    ///
    /// Remedy: write a page before the end.
    NoPages,
    /// The format is of a whole document, and other pages were written than all that there
    /// are, in their order.
    ///
    /// Remedy: write every page in turn, or make a document of the pages that are wanted.
    NotTheWhole,
    /// The document has no semantic HTML.
    AccessibleHtml(AccessibleHtmlError),
    /// The document is not the PDF/A that was asked for.
    NotArchival(NotArchival),
    /// A stream of PWG Raster has no such page.
    Pwg(PwgError),
    /// A page is drawn in square pixels, and [`OutputOptions::pwg`] says that they are not.
    ///
    /// Remedy: state one resolution for both directions.
    Resolutions {
        /// [`PwgPage::cross_feed_resolution`].
        cross_feed: u32,
        /// [`PwgPage::feed_resolution`].
        feed: u32,
    },
}

impl core::fmt::Display for OutputError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let place = |page: &u32| u64::from(*page) + 1;
        match self {
            OutputError::UnknownFormat { name } => write!(f, "no format is called {name:?}"),
            OutputError::NoSuchPage { page } => {
                write!(f, "the document has no page {}", place(page))
            }
            OutputError::NotAPicture { page } => {
                write!(f, "page {} is no picture that the format has", place(page))
            }
            OutputError::PageAgain { page } => {
                write!(f, "a file of the format has page {} once", place(page))
            }
            OutputError::NoPages => f.write_str("a file of the format has a page, and none came"),
            OutputError::NotTheWhole => {
                f.write_str("the format is of all the pages of a document, in their order")
            }
            OutputError::AccessibleHtml(error) => error.fmt(f),
            OutputError::NotArchival(error) => error.fmt(f),
            OutputError::Pwg(error) => error.fmt(f),
            OutputError::Resolutions { cross_feed, feed } => write!(
                f,
                "a page is drawn in square pixels, and not {cross_feed} by {feed} to an inch"
            ),
        }
    }
}

impl std::error::Error for OutputError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            OutputError::AccessibleHtml(error) => Some(error),
            OutputError::NotArchival(error) => Some(error),
            OutputError::Pwg(error) => Some(error),
            _ => None,
        }
    }
}

impl From<AccessibleHtmlError> for OutputError {
    fn from(error: AccessibleHtmlError) -> OutputError {
        OutputError::AccessibleHtml(error)
    }
}

impl From<NotArchival> for OutputError {
    fn from(error: NotArchival) -> OutputError {
        OutputError::NotArchival(error)
    }
}

impl From<PwgError> for OutputError {
    fn from(error: PwgError) -> OutputError {
        OutputError::Pwg(error)
    }
}

/// Writes pages of a document in one format, a page at a time.
///
/// Where each page is a file of its own ([`OutputFormat::is_paged`]) the parts say which
/// ([`OutputPart::file`]), and otherwise all of them are the one file.
///
/// ```
/// # let mut builder = tinker_pdf::DocumentBuilder::new();
/// # builder.add_base_font(b"F1", b"Helvetica");
/// # builder.add_page(300.0, 200.0, |page| {
/// #     page.text(b"F1", 12.0, 20.0, 170.0, "Rates");
/// #     page.text(b"F1", 12.0, 20.0, 150.0, "Water is 31.20.");
/// # });
/// # let document = tinker_pdf::Document::open(builder.finish())?;
/// use tinker_pdf::{OutputOptions, PageWriter};
///
/// let mut writer = PageWriter::new(&document, "text-json", &OutputOptions::default())?;
/// assert_eq!(writer.format().media_type, "application/json");
/// let mut file = Vec::new();
/// for page in 0..document.page_count() {
///     file.extend(writer.page(page)?.bytes);
/// }
/// file.extend(writer.finish()?.bytes);
/// let text = String::from_utf8(file)?;
/// assert!(text.starts_with('{') && text.contains("Water is 31.20."));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct PageWriter {
    format: &'static Format,
    asked: Asked,
    /// What the pages go into as they come, for a format that has such.
    stream: Option<Begun>,
}

impl PageWriter {
    /// A writer of pages of `document` in the format called `format`
    /// ([`OutputFormat::named`]), which has written none yet.
    ///
    /// # Errors
    /// [`OutputError::UnknownFormat`] where none is called so.
    pub fn new(
        document: &Document,
        format: &str,
        options: &OutputOptions,
    ) -> Result<PageWriter, OutputError> {
        let known = Format::named(format).ok_or_else(|| OutputError::UnknownFormat {
            name: format.to_owned(),
        })?;
        Ok(PageWriter {
            format: known,
            stream: match known.made {
                Made::InTurn(begun) => Some(begun(options)),
                Made::Picture(..) | Made::File(_) | Made::Whole(_) => None,
            },
            asked: Asked {
                document: document.clone(),
                options: options.clone(),
                pages: Vec::new(),
            },
        })
    }

    /// The format that it writes.
    #[must_use]
    pub fn format(&self) -> OutputFormat {
        self.format.described()
    }

    /// Writes the page `page`, from 0, after those that were written: whichever is wanted
    /// next, and as often as it is.
    ///
    /// # Errors
    /// [`OutputError`]. The page is then not written, and nothing else is changed.
    pub fn page(&mut self, page: u32) -> Result<OutputPart, OutputError> {
        let own = self.asked.document.page(page);
        let own = own.ok_or(OutputError::NoSuchPage { page })?;
        let mut part = OutputPart::default();
        let written = match self.format.made {
            Made::Picture(samples, write) => {
                let bitmap = own.render(&samples.asked(&self.asked.options.render));
                let written = write(&bitmap, &self.asked.options);
                part.warn(bitmap.warnings, OutputWarning::Render);
                written.map(|bytes| part.bytes = bytes)
            }
            Made::File(write) => write(&self.asked, &own, &mut part),
            Made::InTurn(_) => {
                let stream = self.stream.as_mut();
                stream
                    .map(|stream| stream.page(&own, &mut part))
                    .transpose()?
            }
            Made::Whole(_) => Some(()),
        };
        written.ok_or(OutputError::NotAPicture { page })?;
        if self.format.is_paged() {
            part.file = u32::try_from(self.asked.pages.len()).unwrap_or(u32::MAX);
        }
        self.asked.pages.push(page);
        Ok(part)
    }

    /// Ends the file that all the pages are in, and hands over the rest of it: nothing for
    /// a format whose pages are files of their own.
    ///
    /// # Errors
    /// [`OutputError`], for pages that make no file of the format.
    pub fn finish(self) -> Result<OutputPart, OutputError> {
        let mut part = OutputPart::default();
        match (self.format.made, self.stream) {
            (Made::Whole(write), _) => write(&self.asked, &mut part)?,
            (_, Some(stream)) => stream.finish(&mut part)?,
            _ => {}
        }
        Ok(part)
    }
}

impl core::fmt::Debug for PageWriter {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("PageWriter")
            .field("format", &self.format.name)
            .field("pages", &self.asked.pages)
            .finish_non_exhaustive()
    }
}

impl OutputPart {
    fn warn<W>(&mut self, warnings: impl IntoIterator<Item = W>, of: fn(W) -> OutputWarning) {
        self.warnings.extend(warnings.into_iter().map(of));
    }
}

// ---- the formats --------------------------------------------------------------------

/// A format: what it is called, what its files are, and what makes them.
struct Format {
    name: &'static str,
    extension: &'static str,
    media_type: &'static str,
    made: Made,
}

/// What makes the files of a format.
#[derive(Clone, Copy)]
enum Made {
    /// Each page is one, written from the picture that it is drawn as; `None` for what is
    /// no picture that the format has.
    Picture(Samples, fn(&Bitmap, &OutputOptions) -> Option<Vec<u8>>),
    /// Each page is one, written from the page itself; `None` likewise.
    File(fn(&Asked, &Page, &mut OutputPart) -> Option<()>),
    /// All of them are one, which they go into as they come.
    InTurn(fn(&OutputOptions) -> Begun),
    /// All of them are one, which is written when all have come.
    Whole(fn(&Asked, &mut OutputPart) -> Result<(), OutputError>),
}

/// The samples of the picture that a page is drawn as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Samples {
    /// Those that the options say.
    AsAsked,
    Grey,
    Ink,
}

/// A file that is begun, and has no page yet or some.
type Begun = Box<dyn Stream + Send + Sync>;

/// A file that pages go into as they come.
trait Stream {
    /// Puts a page into it, and what is ready of it into `part`.
    fn page(&mut self, page: &Page, part: &mut OutputPart) -> Result<(), OutputError>;

    /// Ends it, and puts the rest of it into `part`.
    fn finish(self: Box<Self>, part: &mut OutputPart) -> Result<(), OutputError>;
}

use Made::{File, InTurn, Picture, Whole};
use Samples::{AsAsked, Grey, Ink};

/// Every format, a line to each: its name, the extension and the media type of its files,
/// and what makes them.
#[rustfmt::skip]
const FORMATS: &[Format] = &[
    of("png", "png", "image/png", Picture(AsAsked, |own, _| own.to_png())),
    of("pbm", "pbm", "image/x-portable-bitmap", File(pbm)),
    of("pgm", "pgm", "image/x-portable-graymap", Picture(Grey, |own, _| own.to_netpbm(NetpbmKind::Pgm))),
    of("ppm", "ppm", "image/x-portable-pixmap", Picture(AsAsked, |own, _| own.to_netpbm(NetpbmKind::Ppm))),
    of("pam", "pam", "image/x-portable-arbitrarymap", Picture(AsAsked, |own, _| own.to_netpbm(NetpbmKind::Pam))),
    of("pkm", "pkm", "image/x-portable-arbitrarymap", Picture(Ink, |own, with| own.to_netpbm(NetpbmKind::Pkm(with.screening)))),
    of("pwg", "pwg", "image/pwg-raster", InTurn(pwg)),
    of("svg", "svg", "image/svg+xml", File(svg)),
    of("trace", "xml", "application/xml", InTurn(trace)),
    of("command-stream", "tpcmd", "application/octet-stream", File(command_stream)),
    of("text", "txt", "text/plain", InTurn(text)),
    of("text-json", "json", "application/json", InTurn(|with| structured(TextFormat::Json, with))),
    of("text-xml", "xml", "application/xml", InTurn(|with| structured(TextFormat::Xml, with))),
    of("text-html", "html", "text/html", InTurn(|with| structured(TextFormat::Html, with))),
    of("layout-text", "txt", "text/plain", Whole(layout_text)),
    of("markdown", "md", "text/markdown", Whole(|own, part| own.said(part, |all, _| all.markdown()))),
    of("chunks", "json", "application/json", Whole(|own, part| own.said(part, |all, with| all.chunks(&with.chunks).to_json()))),
    of("accessible-html", "html", "text/html", Whole(accessible_html)),
    of("tables-csv", "csv", "text/csv", Whole(|own, part| own.tables(TableFormat::Csv, part))),
    of("tables-json", "json", "application/json", Whole(|own, part| own.tables(TableFormat::Json, part))),
    of("tables-markdown", "md", "text/markdown", Whole(|own, part| own.tables(TableFormat::Markdown, part))),
    of("tables-html", "html", "text/html", Whole(|own, part| own.tables(TableFormat::Html, part))),
    of("tsv", "tsv", "text/tab-separated-values", Whole(|own, part| own.words(part, |all| Some(all.tsv())))),
    of("bbox-html", "html", "text/html", Whole(|own, part| own.words(part, |all| Some(all.bbox_html())))),
    of("hocr", "hocr", "text/html", Whole(|own, part| own.each_once()?.words(part, |all| Some(all.hocr())))),
    of("alto", "xml", "application/xml", Whole(|own, part| own.each_once()?.words(part, WordBoxes::alto))),
    of("page-xml", "xml", "application/xml", File(page_xml)),
    of("pdf", "pdf", "application/pdf", Whole(pdf)),
];

const fn of(
    name: &'static str,
    extension: &'static str,
    media_type: &'static str,
    made: Made,
) -> Format {
    Format {
        name,
        extension,
        media_type,
        made,
    }
}

impl Format {
    fn named(name: &str) -> Option<&'static Format> {
        let mut formats = FORMATS.iter();
        formats.find(|own| own.name.eq_ignore_ascii_case(name))
    }

    fn is_paged(&self) -> bool {
        matches!(self.made, Made::Picture(..) | Made::File(_))
    }

    fn described(&self) -> OutputFormat {
        OutputFormat {
            name: self.name.to_owned(),
            extension: self.extension.to_owned(),
            media_type: self.media_type.to_owned(),
            is_paged: self.is_paged(),
        }
    }
}

impl Samples {
    fn asked(self, render: &RenderOptions) -> RenderOptions {
        let mut render = render.clone();
        match self {
            Samples::AsAsked => {}
            Samples::Grey => render.format = PixelFormat::Gray8,
            Samples::Ink => (render.format, render.allow_cmyk) = (PixelFormat::CmykA8, true),
        }
        render
    }
}

// ---- a file for each page --------------------------------------------------------------

/// The page halftoned to one bit a pixel as it is drawn, not a picture of it.
fn pbm(own: &Asked, page: &Page, part: &mut OutputPart) -> Option<()> {
    let bits = page.render_bilevel(&own.options.render, own.options.screening);
    part.bytes = bits.to_pbm()?;
    part.warn(bits.warnings, OutputWarning::Render);
    Some(())
}

fn svg(own: &Asked, page: &Page, part: &mut OutputPart) -> Option<()> {
    let svg = page.to_svg(&own.options.svg);
    part.bytes = svg.markup.into_bytes();
    part.warn(svg.warnings, OutputWarning::Svg);
    Some(())
}

fn command_stream(_: &Asked, page: &Page, part: &mut OutputPart) -> Option<()> {
    part.bytes = page.command_stream();
    Some(())
}

fn page_xml(own: &Asked, page: &Page, part: &mut OutputPart) -> Option<()> {
    let words = vec![page.word_boxes(&own.options.words)];
    let mut written = own.document.boxes_of(words).page_xml();
    part.bytes = written.pop()?.into_bytes();
    Some(())
}

// ---- a file that the pages go into ----------------------------------------------------

/// The text of one page after another's.
struct PlainText(TextOptions);

fn text(options: &OutputOptions) -> Begun {
    Box::new(PlainText(options.text))
}

impl Stream for PlainText {
    fn page(&mut self, page: &Page, part: &mut OutputPart) -> Result<(), OutputError> {
        let text = page.text_with(&self.0);
        part.bytes = text.plain_text().into_bytes();
        part.warn(text.warnings, OutputWarning::Text);
        Ok(())
    }

    fn finish(self: Box<Self>, _: &mut OutputPart) -> Result<(), OutputError> {
        Ok(())
    }
}

/// The text of the pages with its structure.
struct Structured {
    writer: TextWriter,
    read: TextOptions,
    has_images: bool,
}

fn structured(format: TextFormat, options: &OutputOptions) -> Begun {
    Box::new(Structured {
        writer: TextWriter::with_options(format, options.writer),
        read: options.text,
        has_images: options.writer.image_blocks,
    })
}

impl Stream for Structured {
    fn page(&mut self, page: &Page, part: &mut OutputPart) -> Result<(), OutputError> {
        let text = page.text_with(&self.read);
        let images = self.has_images.then(|| page.image_blocks());
        let images = images.unwrap_or_default();
        self.writer
            .page_with_images(&page.text_frame(), &text, &images);
        part.bytes = self.writer.take().into_bytes();
        part.warn(text.warnings, OutputWarning::Text);
        Ok(())
    }

    fn finish(self: Box<Self>, part: &mut OutputPart) -> Result<(), OutputError> {
        part.bytes = self.writer.finish().into_bytes();
        Ok(())
    }
}

/// The calls that draw the pages. Bytes in memory take whatever is written to them, so
/// there is no error of theirs.
struct Trace(TraceWriter<Vec<u8>>);

fn trace(options: &OutputOptions) -> Begun {
    Box::new(Trace(TraceWriter::new(options.trace.clone(), Vec::new())))
}

impl Stream for Trace {
    fn page(&mut self, page: &Page, part: &mut OutputPart) -> Result<(), OutputError> {
        let _ = self.0.page(page);
        part.bytes = self.0.take();
        Ok(())
    }

    fn finish(self: Box<Self>, part: &mut OutputPart) -> Result<(), OutputError> {
        part.bytes = self.0.finish().unwrap_or_default();
        Ok(())
    }
}

/// A stream of PWG Raster.
struct Pwg {
    stream: PwgRaster,
    says: PwgPage,
    render: RenderOptions,
    /// Whether the next page is on the back of a sheet, if any is.
    is_back: bool,
}

fn pwg(options: &OutputOptions) -> Begun {
    let says = options.pwg.clone();
    let mut render = options.render.clone();
    render.scale = f64::from(says.cross_feed_resolution) / 72.0;
    if let Some(format) = says.samples.pixel_format() {
        render.format = format;
        render.allow_cmyk |= says.samples.color_space == PwgColorSpace::Cmyk;
    }
    Box::new(Pwg {
        stream: PwgRaster::new(options.total_pages),
        says,
        render,
        is_back: false,
    })
}

impl Stream for Pwg {
    fn page(&mut self, page: &Page, part: &mut OutputPart) -> Result<(), OutputError> {
        let mut says = self.says.clone();
        let (cross_feed, feed) = (says.cross_feed_resolution, says.feed_resolution);
        if cross_feed != feed {
            return Err(OutputError::Resolutions { cross_feed, feed });
        }
        if !self.is_back {
            says.back = None;
        }
        let warnings = if says.samples.bits_per_color == 1 {
            // Halftoned as it is drawn, by the document's halftones where that is asked.
            let bits = page.render_bilevel(&self.render, says.screening);
            self.stream.add_bilevel(&bits, &says)?;
            bits.warnings
        } else if says.samples.pixel_format().is_some() {
            let bitmap = page.render(&self.render);
            self.stream.add(&bitmap, &says)?;
            bitmap.warnings
        } else {
            let plates = page.separations(&SeparationOptions {
                render: self.render.clone(),
                ..SeparationOptions::default()
            });
            self.stream.add_separations(&plates, &says)?;
            plates.warnings
        };
        self.is_back = !self.is_back;
        part.bytes = self.stream.take();
        part.warn(warnings, OutputWarning::Render);
        Ok(())
    }

    fn finish(self: Box<Self>, part: &mut OutputPart) -> Result<(), OutputError> {
        part.bytes = self.stream.finish()?;
        Ok(())
    }
}

// ---- a file of all the pages -----------------------------------------------------------

/// What a writer was asked for: the pages, as they came, of a document.
struct Asked {
    document: Document,
    options: OutputOptions,
    pages: Vec<u32>,
}

impl Asked {
    /// Whether the pages are all that the document has, in their order.
    fn is_the_whole(&self) -> bool {
        let all = 0..self.document.page_count();
        self.pages.iter().copied().eq(all)
    }

    /// The pages, those together that follow on one another in the document.
    fn runs(&self) -> Vec<Range<u32>> {
        let mut runs: Vec<Range<u32>> = Vec::new();
        for &page in &self.pages {
            match runs.last_mut() {
                Some(run) if run.end == page => run.end += 1,
                _ => runs.push(page..page.saturating_add(1)),
            }
        }
        runs
    }

    /// These, where there is none twice.
    fn each_once(&self) -> Result<&Asked, OutputError> {
        let mut seen = BTreeSet::new();
        let twice = self.pages.iter().find(|page| !seen.insert(**page));
        match twice {
            Some(&page) => Err(OutputError::PageAgain { page }),
            None => Ok(self),
        }
    }

    /// What a save writes a document of them from, and with: the document itself where they
    /// are all that it has, and otherwise a piece of it that has them alone.
    fn edited(&self) -> Result<(DocumentEditor, SaveOptions), OutputError> {
        if self.pages.is_empty() {
            return Err(OutputError::NoPages);
        }
        let options = &self.options.save;
        if self.is_the_whole() {
            return Ok((self.document.editor(), options.clone()));
        }
        let piece = Piece {
            name: String::new(),
            pages: self.pages.clone(),
        };
        // It has pages, and the document has each of them.
        let editor = piece.editor(&self.document);
        Ok((editor.map_err(|_| OutputError::NoPages)?, alone(options)))
    }

    /// Their words with their boxes, as `write` writes them.
    fn words(
        &self,
        part: &mut OutputPart,
        write: fn(&WordBoxes) -> Option<String>,
    ) -> Result<(), OutputError> {
        let pages = self.pages.iter();
        let pages = pages.filter_map(|page| self.document.page(*page));
        let words = pages.map(|page| page.word_boxes(&self.options.words));
        let all = self.document.boxes_of(words.collect());
        part.bytes = write(&all).ok_or(OutputError::NoPages)?.into_bytes();
        Ok(())
    }

    /// Their tables: one that a page break cuts is one table where the pages follow on one
    /// another here as well.
    fn tables(&self, format: TableFormat, part: &mut OutputPart) -> Result<(), OutputError> {
        let mut writer = TableWriter::new(format);
        for run in self.runs() {
            for own in self.document.tables(run, &self.options.tables) {
                writer.page(&own);
                let page = own.index;
                let warnings = own.warnings.into_iter();
                part.warnings
                    .extend(warnings.map(|warning| OutputWarning::Tables { page, warning }));
            }
        }
        part.bytes = writer.finish().into_bytes();
        Ok(())
    }

    /// What they say, as `write` writes it.
    fn said(
        &self,
        part: &mut OutputPart,
        write: fn(&Export, &OutputOptions) -> String,
    ) -> Result<(), OutputError> {
        let mut all = Export::default();
        for run in self.runs() {
            let mut options = self.options.export.clone();
            options.pages = Some(run);
            let own = self.document.export(&options);
            all.blocks.extend(own.blocks);
            part.warn(own.warnings, OutputWarning::Export);
        }
        part.bytes = write(&all, &self.options).into_bytes();
        Ok(())
    }
}

fn layout_text(own: &Asked, part: &mut OutputPart) -> Result<(), OutputError> {
    let text = own
        .document
        .layout_text_ranges(&own.runs(), &own.options.layout);
    part.bytes = text.bytes;
    part.warn(text.warnings, OutputWarning::Layout);
    let (transliterated, unencodable) = (text.transliterated, text.unencodable);
    if transliterated > 0 || unencodable > 0 {
        part.warnings.push(OutputWarning::Encoding {
            transliterated,
            unencodable,
        });
    }
    Ok(())
}

fn accessible_html(own: &Asked, part: &mut OutputPart) -> Result<(), OutputError> {
    if !own.is_the_whole() {
        return Err(OutputError::NotTheWhole);
    }
    let html = own.document.accessible_html(&own.options.accessible_html)?;
    part.bytes = html.markup.into_bytes();
    part.warn(html.warnings, OutputWarning::AccessibleHtml);
    Ok(())
}

fn pdf(own: &Asked, part: &mut OutputPart) -> Result<(), OutputError> {
    let (mut editor, options) = own.edited()?;
    let mut saved = match &own.options.archival {
        Some(profile) => write::save_archival(&mut editor, &options, profile)?,
        None => write::save(&mut editor, &options),
    };
    part.bytes = std::mem::take(&mut saved.bytes);
    part.saved = Some(saved);
    Ok(())
}
