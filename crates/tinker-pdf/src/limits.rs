//! What one document is held to, for the host that opens it: each cap that the engine holds a
//! document's bytes to, as a field with the cap for its default, and the most that each may be.
//!
//! The value is the host's ([`crate::OpenOptions::limits`]); what reads a document finds it on
//! the document ([`of`]), so that a view of it, an earlier revision of it and a document that
//! is attached to it are held to the same.
//!
//! Feature documentation: `docs/features/opening.md`, "What a document is held to", and
//! `docs/design/resource-exhaustion.md`, "Limits a caller sets".

use std::sync::Arc;

use tinker_pdf_3d::{MAX_DECODED_BYTES, MAX_DECODE_STEPS, MAX_DRAWN_SAMPLES, MAX_INSTANCES};
use tinker_pdf_color::function::{MAX_PS_DEPTH, MAX_PS_TOKENS};
use tinker_pdf_color::icc::IccLimits;
use tinker_pdf_content::{
    objects::MAX_OBJECT_BYTES, ContentLimits as Interpreted, MAX_FORM_DEPTH, MAX_GROUP_RUNS,
    MAX_OPERANDS, MAX_PATH_SEGMENTS,
};
use tinker_pdf_cos::limits::Held;
pub use tinker_pdf_cos::limits::{ModelLimits, ObjectLimits, ScriptLimits};
use tinker_pdf_cos::CosDocument;
#[cfg(any(feature = "html", feature = "images", feature = "xps"))]
use tinker_pdf_filters::Limits as FilterLimits;
use tinker_pdf_filters::{
    Jbig2Limits, MAX_ANIMATION_SAMPLES, MAX_BMP_SAMPLES, MAX_GIF_SAMPLES, MAX_PNG_SAMPLES,
    MAX_TIFF_SAMPLES, MAX_WEBP_SAMPLES,
};
use tinker_pdf_font::container::MAX_UNPACKED_FACE;
use tinker_pdf_render::{RenderLimits, MAX_DISPLAY_LIST_BYTES};

#[cfg(feature = "comics")]
use crate::cbz::{RarLimits, SevenZipLimits, TarLimits};
use crate::cbz::{ZipLimits, MAX_CBZ_PAGES, MAX_SYNTHESISED_PDF};
use crate::gunzip::{MAX_GUNZIPPED_BYTES, MAX_GZIP_NESTING};
use crate::paths::MAX_OCF_PATH_LEN;
use crate::standalone::MAX_PROLOG_BYTES;
#[cfg(feature = "svg")]
use crate::SvgLimits;
use crate::XmlLimits;
#[cfg(feature = "html")]
use crate::{BoxLayoutLimits, CssLimits};

/// The caps of the readers that a build may be made without ([`crate::BuildFeature`]), by
/// number. A limit has its name and its default in every build, so that what sets one is the
/// same code in each; where the reader is in the build, the number is held to be its own.
macro_rules! caps_of_parts {
    ($($feature:tt { $($name:ident = $cap:expr, $own:path;)+ })+) => {$($(
        const $name: usize = $cap;
        #[cfg(feature = $feature)]
        const _: () = assert!($name == $own);
    )+)+};
}

caps_of_parts! {
    "comics" {
        COMIC_INFO_BYTES = 64 << 10, crate::cbz::MAX_COMIC_INFO_BYTES;
        RAR_ENTRIES = 16_384, crate::cbz::rar_limits::MAX_RAR_ENTRIES;
        RAR_HEADER_BYTES = 65_536, crate::cbz::rar_limits::MAX_RAR_HEADER_BYTES;
        RAR_NAME_LEN = 1_024, crate::cbz::rar_limits::MAX_RAR_NAME_LEN;
        SEVEN_ZIP_ENTRIES = 16_384, crate::cbz::sevenz_limits::MAX_7Z_ENTRIES;
        SEVEN_ZIP_FOLDERS = 4_096, crate::cbz::sevenz_limits::MAX_7Z_FOLDERS;
        SEVEN_ZIP_CODERS = 32, crate::cbz::sevenz_limits::MAX_7Z_CODERS;
        SEVEN_ZIP_UNPACKED = 1 << 30, crate::cbz::sevenz_limits::MAX_7Z_UNPACKED;
        SEVEN_ZIP_NAME_LEN = 1_024, crate::cbz::sevenz_limits::MAX_7Z_NAME_LEN;
        TAR_ENTRIES = 16_384, crate::cbz::tar_limits::MAX_TAR_ENTRIES;
        TAR_NAME_LEN = 1_024, crate::cbz::tar_limits::MAX_TAR_NAME_LEN;
    }
    "epub" {
        NAV_DEPTH = 8, crate::epub::nav::MAX_NAV_DEPTH;
        NAV_SIBLINGS = 4_096, crate::epub::nav::MAX_NAV_SIBLINGS;
    }
    "html" {
        EPUB_MANIFEST_ITEMS = 8_192, crate::epub::MAX_EPUB_MANIFEST_ITEMS;
        EPUB_SPINE_ITEMS = 4_096, crate::epub::MAX_EPUB_SPINE_ITEMS;
        EPUB_FALLBACK_DEPTH = 16, crate::epub::MAX_EPUB_FALLBACK_DEPTH;
    }
    "mail" {
        MAIL_PARTS = 1_000, crate::mail::MAX_MAIL_PARTS;
        MAIL_NESTING = 32, crate::mail::MAX_MAIL_NESTING;
    }
    "markdown" {
        MARKDOWN_NESTING = 100, crate::markdown::MAX_MARKDOWN_NESTING;
        MARKDOWN_REFERENCE_BYTES = 100 << 10, crate::markdown::MAX_MARKDOWN_REFERENCE_BYTES;
    }
    "text" {
        TEXT_CHARACTERS = 16_000_000, crate::plain_text::MAX_TEXT_CHARACTERS;
    }
    "xps" {
        XPS_PARTS = 8_192, crate::xps::MAX_XPS_PARTS;
        XPS_PAGES = 4_096, crate::xps::MAX_XPS_PAGES;
        XPS_ELEMENTS = 1 << 20, crate::xps::MAX_XPS_ELEMENTS;
        XPS_SEGMENTS = 1 << 23, crate::xps::MAX_XPS_SEGMENTS;
        XPS_GLYPHS = 1 << 21, crate::xps::MAX_XPS_GLYPHS;
        XPS_RESOURCE_DEPTH = 16, crate::xps::MAX_XPS_RESOURCE_DEPTH;
        XPS_VISUAL_DEPTH = 8, crate::xps::MAX_XPS_VISUAL_DEPTH;
    }
}

/// What a document is held to while it is opened, read, drawn and searched
/// ([`crate::OpenOptions::limits`]): the most of each thing that its bytes may ask the engine
/// for, in groups, each limit by the name of the constant that it is where nobody set it.
///
/// Past a limit is what is past the engine's own caps, which these are: the document is
/// refused, or what is past the limit is left out, by the error or the warning that the cap
/// has. A server that opens what strangers send it sets them lower; a host that knows its
/// documents sets them higher, up to what [`DocumentLimits::ceilings`] has for each, past which
/// nothing is opened ([`crate::OpenError::Limit`]).
///
/// `0` is a value as any other: nothing of what the limit counts is let through.
///
/// ```
/// use tinker_pdf::{
///     Document, DocumentBuilder, DocumentLimits, LimitRefusal, ModelLimits, ObjectLimits,
///     OpenError, OpenOptions, ScriptLimits,
/// };
///
/// let mut builder = DocumentBuilder::new();
/// for _ in 0..3 {
///     builder.add_page(200.0, 200.0, |_| {});
/// }
/// let bytes = builder.finish();
///
/// let limits = DocumentLimits {
///     objects: ObjectLimits { max_decoded_stream: 16 << 20, ..ObjectLimits::default() },
///     model: ModelLimits { max_pages: 2, ..ModelLimits::default() },
///     scripts: ScriptLimits { max_script_steps: 10_000, ..ScriptLimits::default() },
///     ..DocumentLimits::default()
/// };
/// let options = OpenOptions::default().with_limits(limits);
/// let doc = Document::open_with(bytes.clone(), &options)?;
/// assert_eq!(doc.limits(), limits);
/// assert_eq!(doc.page_count(), 2);
///
/// // As far as its ceiling, and no further.
/// let mut limits = DocumentLimits::default();
/// limits.model.max_pages = DocumentLimits::ceilings().model.max_pages + 1;
/// let refused = Document::open_with(bytes, &OpenOptions::default().with_limits(limits));
/// let Err(OpenError::Limit(LimitRefusal { limit, asked, ceiling })) = refused else {
///     panic!("a limit past its ceiling is refused");
/// };
/// assert_eq!((limit, asked), ("model.max_pages", ceiling + 1));
/// assert_eq!(DocumentLimits::default(), DocumentLimits::DEFAULT);
/// # Ok::<(), OpenError>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DocumentLimits {
    /// How the objects of its file are read, and its streams.
    pub objects: ObjectLimits,
    /// Its pages, its trees and what it says of itself.
    pub model: ModelLimits,
    /// The scripts of its form.
    pub scripts: ScriptLimits,
    /// Its pictures, as they are decoded.
    pub images: ImageLimits,
    /// Its colour profiles, and the functions that its colours go through.
    pub colours: ColourLimits,
    /// The content of its pages, as it is run.
    pub content: ContentLimits,
    /// Its pages, as they are drawn.
    pub drawing: DrawingLimits,
    /// One that is no PDF, as it is made one.
    pub formats: FormatLimits,
    /// The ZIP archive that a comic, a book or a fixed document is.
    pub zip: ZipLimits,
    /// A comic that is an archive of another format.
    pub archives: ArchiveLimits,
    /// Each part of it that is XML or HTML.
    pub xml: XmlLimits,
    /// The style sheets of a book, all together.
    #[cfg(feature = "html")]
    pub css: CssLimits,
    /// What is laid out in lines and boxes, all together.
    #[cfg(feature = "html")]
    pub layout: BoxLayoutLimits,
    /// Each of its pictures that is SVG.
    #[cfg(feature = "svg")]
    pub svg: SvgLimits,
    /// What is read out of it beside its pages' looks.
    pub reading: ReadingLimits,
    /// Its words, as they are searched, indexed and compared.
    pub search: SearchLimits,
    /// Its artworks in three dimensions.
    pub artwork: ArtworkLimits,
}

/// What the pictures of a document are held to while they are decoded
/// ([`DocumentLimits::images`]). One past a limit is drawn as far as it was decoded, or as a
/// picture that does not decode is.
///
/// ```
/// use tinker_pdf::{DocumentLimits, ImageLimits};
///
/// let limits = DocumentLimits {
///     images: ImageLimits { max_jbig2_symbols: 1_000, ..ImageLimits::default() },
///     ..DocumentLimits::default()
/// };
/// assert!(limits.images.max_jbig2_symbols < ImageLimits::DEFAULT.max_jbig2_symbols);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageLimits {
    /// Samples of one PNG picture that a document of another format has, or is.
    pub max_png_samples: u64,
    /// Samples of one TIFF picture.
    pub max_tiff_samples: u64,
    /// Samples of one BMP picture.
    pub max_bmp_samples: u64,
    /// Samples of one GIF picture.
    pub max_gif_samples: u64,
    /// Samples of one WebP picture.
    pub max_webp_samples: u64,
    /// Samples of all the frames of one animation.
    pub max_animation_samples: u64,
    /// Symbols that one dictionary of a JBIG2 image takes in, and makes.
    pub max_jbig2_symbols: u32,
    /// Pixels that the symbols of one such dictionary decode to.
    pub max_jbig2_symbol_pixels: u64,
    /// How many times as wide, or as high, as its page one symbol is.
    pub max_jbig2_symbol_page_multiple: u32,
    /// Symbols that one text region of a JBIG2 image places.
    pub max_jbig2_text_instances: u32,
    /// Lines of one code table that a JBIG2 image has of its own.
    pub max_jbig2_table_lines: usize,
    /// Work of decoding one JBIG2 image, for each of its pixels.
    pub max_jbig2_work_multiple: u64,
}

impl ImageLimits {
    /// The engine's own caps.
    pub const DEFAULT: ImageLimits = ImageLimits {
        max_png_samples: MAX_PNG_SAMPLES,
        max_tiff_samples: MAX_TIFF_SAMPLES,
        max_bmp_samples: MAX_BMP_SAMPLES,
        max_gif_samples: MAX_GIF_SAMPLES,
        max_webp_samples: MAX_WEBP_SAMPLES,
        max_animation_samples: MAX_ANIMATION_SAMPLES,
        max_jbig2_symbols: Jbig2Limits::DEFAULT.max_symbols,
        max_jbig2_symbol_pixels: Jbig2Limits::DEFAULT.max_symbol_pixels,
        max_jbig2_symbol_page_multiple: Jbig2Limits::DEFAULT.max_symbol_page_multiple,
        max_jbig2_text_instances: Jbig2Limits::DEFAULT.max_text_instances,
        max_jbig2_table_lines: Jbig2Limits::DEFAULT.max_table_lines,
        max_jbig2_work_multiple: Jbig2Limits::DEFAULT.max_work_multiple,
    };

    /// Those of a PNG picture that is decoded into `bytes`, as its decoder takes them.
    #[cfg(any(feature = "html", feature = "images", feature = "xps"))]
    pub(crate) fn png(&self, bytes: usize) -> FilterLimits {
        self.decoded(bytes, self.max_png_samples)
    }

    /// Those of a TIFF picture.
    #[cfg(any(feature = "images", feature = "xps"))]
    pub(crate) fn tiff(&self, bytes: usize) -> FilterLimits {
        self.decoded(bytes, self.max_tiff_samples)
    }

    /// Those of a BMP picture.
    #[cfg(feature = "images")]
    pub(crate) fn bmp(&self, bytes: usize) -> FilterLimits {
        self.decoded(bytes, self.max_bmp_samples)
    }

    /// Those of a GIF picture.
    #[cfg(any(feature = "html", feature = "images"))]
    pub(crate) fn gif(&self, bytes: usize) -> FilterLimits {
        self.decoded(bytes, self.max_gif_samples)
    }

    /// Those of a WebP picture.
    #[cfg(any(feature = "html", feature = "images"))]
    pub(crate) fn webp(&self, bytes: usize) -> FilterLimits {
        self.decoded(bytes, self.max_webp_samples)
    }

    #[cfg(any(feature = "html", feature = "images", feature = "xps"))]
    fn decoded(&self, bytes: usize, samples: u64) -> FilterLimits {
        let limits = FilterLimits::new(bytes).with_samples(samples);
        limits.with_animation_samples(self.max_animation_samples)
    }

    /// Those of a JBIG2 image, as its decoder takes them.
    pub(crate) fn jbig2(&self) -> Jbig2Limits {
        Jbig2Limits {
            max_symbols: self.max_jbig2_symbols,
            max_symbol_pixels: self.max_jbig2_symbol_pixels,
            max_symbol_page_multiple: self.max_jbig2_symbol_page_multiple,
            max_text_instances: self.max_jbig2_text_instances,
            max_table_lines: self.max_jbig2_table_lines,
            max_work_multiple: self.max_jbig2_work_multiple,
        }
    }
}

impl Default for ImageLimits {
    fn default() -> ImageLimits {
        ImageLimits::DEFAULT
    }
}

/// What the colour profiles of a document and the functions that its colours go through are
/// held to ([`DocumentLimits::colours`]). A profile past a limit is not read, and its colours
/// are those of the space it stands in for; a function past one is not read either.
///
/// ```
/// use tinker_pdf::{ColourLimits, DocumentLimits};
///
/// let limits = DocumentLimits {
///     colours: ColourLimits { max_icc_bytes: 1 << 20, ..ColourLimits::default() },
///     ..DocumentLimits::default()
/// };
/// assert!(limits.colours.max_icc_bytes < ColourLimits::DEFAULT.max_icc_bytes);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColourLimits {
    /// Tags of one ICC profile.
    pub max_icc_tags: u32,
    /// Bytes of one ICC profile.
    pub max_icc_bytes: usize,
    /// Colours that one named colour profile lists.
    pub max_named_colours: usize,
    /// Entries of the tables that one tag of a profile has.
    pub max_clut_entries: usize,
    /// Elements that one multi-process tag of a profile chains.
    pub max_mpe_elements: usize,
    /// Operations of one calculator of a profile, and steps of one run of it.
    pub max_calc_operations: usize,
    /// Values on such a calculator's stack.
    pub max_calc_stack: usize,
    /// Such calculators, and their conditional streams, within one another.
    pub max_calc_depth: usize,
    /// Temporary channels of such a calculator.
    pub max_calc_temporaries: usize,
    /// Steps that the calculators of one tag take while it is read.
    pub max_calc_work: usize,
    /// Wavelengths of one spectrum of a profile.
    pub max_spectral_steps: usize,
    /// Tokens of one PostScript calculator function.
    pub max_ps_tokens: usize,
    /// Procedures of such a function within one another.
    pub max_ps_depth: u32,
}

impl ColourLimits {
    /// The engine's own caps.
    pub const DEFAULT: ColourLimits = ColourLimits {
        max_icc_tags: IccLimits::DEFAULT.max_icc_tags,
        max_icc_bytes: IccLimits::DEFAULT.max_icc_bytes,
        max_named_colours: IccLimits::DEFAULT.max_named_colours,
        max_clut_entries: IccLimits::DEFAULT.max_clut_entries,
        max_mpe_elements: IccLimits::DEFAULT.max_mpe_elements,
        max_calc_operations: IccLimits::DEFAULT.max_calc_operations,
        max_calc_stack: IccLimits::DEFAULT.max_calc_stack,
        max_calc_depth: IccLimits::DEFAULT.max_calc_depth,
        max_calc_temporaries: IccLimits::DEFAULT.max_calc_temporaries,
        max_calc_work: IccLimits::DEFAULT.max_calc_work,
        max_spectral_steps: IccLimits::DEFAULT.max_spectral_steps,
        max_ps_tokens: MAX_PS_TOKENS,
        max_ps_depth: MAX_PS_DEPTH,
    };

    /// Those of a profile, as its parser takes them.
    pub(crate) fn icc(&self) -> IccLimits {
        IccLimits {
            max_icc_tags: self.max_icc_tags,
            max_icc_bytes: self.max_icc_bytes,
            max_named_colours: self.max_named_colours,
            max_clut_entries: self.max_clut_entries,
            max_mpe_elements: self.max_mpe_elements,
            max_calc_operations: self.max_calc_operations,
            max_calc_stack: self.max_calc_stack,
            max_calc_depth: self.max_calc_depth,
            max_calc_temporaries: self.max_calc_temporaries,
            max_calc_work: self.max_calc_work,
            max_spectral_steps: self.max_spectral_steps,
        }
    }
}

impl Default for ColourLimits {
    fn default() -> ColourLimits {
        ColourLimits::DEFAULT
    }
}

/// What the content of a document's pages is held to while it is run
/// ([`DocumentLimits::content`]).
///
/// ```
/// use tinker_pdf::{ContentLimits, DocumentLimits};
///
/// let limits = DocumentLimits {
///     content: ContentLimits { max_group_runs: 200, ..ContentLimits::default() },
///     ..DocumentLimits::default()
/// };
/// assert!(limits.content.max_group_runs < ContentLimits::DEFAULT.max_group_runs);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContentLimits {
    /// Forms, masks and glyphs that are content, within one another.
    pub max_form_depth: u32,
    /// Transparency groups that one page runs the content of.
    pub max_group_runs: u32,
    /// Segments of one path.
    pub max_path_segments: usize,
    /// Operands of one operator, its last ones.
    pub max_operands: usize,
    /// Bytes of the objects of one page, where they are read as objects.
    pub max_object_bytes: usize,
}

impl ContentLimits {
    /// The engine's own caps.
    pub const DEFAULT: ContentLimits = ContentLimits {
        max_form_depth: MAX_FORM_DEPTH,
        max_group_runs: MAX_GROUP_RUNS,
        max_path_segments: MAX_PATH_SEGMENTS,
        max_operands: MAX_OPERANDS,
        max_object_bytes: MAX_OBJECT_BYTES,
    };

    /// Those of a run of content, as the interpreter takes them.
    pub(crate) fn interpreted(&self) -> Interpreted {
        Interpreted {
            max_form_depth: self.max_form_depth,
            max_group_runs: self.max_group_runs,
            max_path_segments: self.max_path_segments,
            max_operands: self.max_operands,
        }
    }
}

impl Default for ContentLimits {
    fn default() -> ContentLimits {
        ContentLimits::DEFAULT
    }
}

/// What the pages of a document are held to while they are drawn
/// ([`DocumentLimits::drawing`]).
///
/// ```
/// use tinker_pdf::{
///     Document, DocumentBuilder, DocumentLimits, DrawingLimits, OpenOptions, RenderOptions,
/// };
///
/// let mut builder = DocumentBuilder::new();
/// builder.add_page(1_000.0, 1_000.0, |_| {});
/// let limits = DocumentLimits {
///     drawing: DrawingLimits { max_page_pixels: 10_000, ..DrawingLimits::default() },
///     ..DocumentLimits::default()
/// };
/// let options = OpenOptions::default().with_limits(limits);
/// let doc = Document::open_with(builder.finish(), &options)?;
/// let drawn = doc.page(0).map(|page| page.render(&RenderOptions::default()));
/// assert_eq!(drawn.map(|drawn| (drawn.width, drawn.height)), Some((100, 100)));
/// assert_eq!(DrawingLimits::DEFAULT, DrawingLimits::default());
/// # Ok::<(), tinker_pdf::OpenError>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DrawingLimits {
    /// Pixels of one page: one that is asked for larger is drawn smaller.
    pub max_page_pixels: u64,
    /// Bytes of colour separations that one render holds.
    pub max_plate_bytes: u64,
    /// Bytes of what is kept of a page that is drawn more than once: one past it is run again
    /// for each time.
    pub max_display_list_bytes: usize,
    /// Tiling patterns painted within one another.
    pub max_pattern_depth: u32,
    /// Vertices of one mesh of a shading.
    pub max_mesh_vertices: usize,
    /// Patches of one mesh.
    pub max_mesh_patches: usize,
    /// Triangles that one mesh is drawn as.
    pub max_mesh_triangles: usize,
    /// Work of drawing one mesh: the pixels that its triangles cover, at 72 to the inch.
    pub max_mesh_work: u64,
}

impl DrawingLimits {
    /// The engine's own caps.
    pub const DEFAULT: DrawingLimits = DrawingLimits {
        max_page_pixels: RenderLimits::DEFAULT.max_page_pixels,
        max_plate_bytes: RenderLimits::DEFAULT.max_plate_bytes,
        max_display_list_bytes: MAX_DISPLAY_LIST_BYTES,
        max_pattern_depth: RenderLimits::DEFAULT.max_pattern_depth,
        max_mesh_vertices: RenderLimits::DEFAULT.max_mesh_vertices,
        max_mesh_patches: RenderLimits::DEFAULT.max_mesh_patches,
        max_mesh_triangles: RenderLimits::DEFAULT.max_mesh_triangles,
        max_mesh_work: RenderLimits::DEFAULT.max_mesh_work,
    };

    /// Those of one render, as the renderer takes them.
    pub(crate) fn render(&self) -> RenderLimits {
        RenderLimits {
            max_page_pixels: self.max_page_pixels,
            max_plate_bytes: self.max_plate_bytes,
            max_pattern_depth: self.max_pattern_depth,
            max_mesh_vertices: self.max_mesh_vertices,
            max_mesh_patches: self.max_mesh_patches,
            max_mesh_triangles: self.max_mesh_triangles,
            max_mesh_work: self.max_mesh_work,
        }
    }
}

impl Default for DrawingLimits {
    fn default() -> DrawingLimits {
        DrawingLimits::DEFAULT
    }
}

/// What a document that is no PDF is held to while it is made one, beside its archive, its
/// markup and its layout ([`DocumentLimits::formats`]).
///
/// ```
/// use tinker_pdf::{Document, DocumentLimits, FormatLimits, OpenOptions};
///
/// let formats = FormatLimits { max_text_characters: 10, ..FormatLimits::DEFAULT };
/// let limits = DocumentLimits { formats, ..DocumentLimits::default() };
/// let options = OpenOptions::default().with_limits(limits);
/// assert!(Document::open_text(b"ten or less".to_vec(), &options).is_err());
/// assert!(Document::open_text(b"ten of it".to_vec(), &options).is_ok());
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FormatLimits {
    /// Bytes of the PDF that it is made.
    pub max_synthesised_pdf: usize,
    /// Bytes that are taken out of gzip files, all together.
    pub max_gunzipped_bytes: usize,
    /// Gzip files within one another.
    pub max_gzip_nesting: usize,
    /// Bytes before the root element of markup, where what it is of is not known otherwise.
    pub max_prolog_bytes: usize,
    /// Pages of a comic.
    pub max_cbz_pages: usize,
    /// Bytes of what a comic says of itself, its `ComicInfo.xml`.
    pub max_comic_info_bytes: usize,
    /// Parts of an XPS package.
    pub max_xps_parts: usize,
    /// Pages of one.
    pub max_xps_pages: usize,
    /// Elements that its pages draw, all together.
    pub max_xps_elements: usize,
    /// Segments of the paths that they draw.
    pub max_xps_segments: usize,
    /// Glyphs that they place.
    pub max_xps_glyphs: usize,
    /// Resources of one that lead to one another.
    pub max_xps_resource_depth: usize,
    /// Brushes of one that are drawings, within one another.
    pub max_xps_visual_depth: usize,
    /// Bytes of one path within a book's container.
    pub max_ocf_path_len: usize,
    /// Items of a book's manifest.
    pub max_epub_manifest_items: usize,
    /// Items of its spine.
    pub max_epub_spine_items: usize,
    /// Items that stand in for one another, one after another.
    pub max_epub_fallback_depth: usize,
    /// Levels of its table of contents.
    pub max_nav_depth: usize,
    /// Entries of one level of that.
    pub max_nav_siblings: usize,
    /// Bytes of one of its fonts once that is out of its container.
    pub max_unpacked_face: usize,
    /// Characters of a plain text, or of a mail.
    pub max_text_characters: usize,
    /// Blocks of a Markdown document within one another.
    pub max_markdown_nesting: usize,
    /// Bytes that the references of one are written out as, or as many as it has itself.
    pub max_markdown_reference_bytes: usize,
    /// Parts of a mail.
    pub max_mail_parts: usize,
    /// Parts of one within one another.
    pub max_mail_nesting: usize,
}

impl FormatLimits {
    /// The engine's own caps.
    pub const DEFAULT: FormatLimits = FormatLimits {
        max_synthesised_pdf: MAX_SYNTHESISED_PDF,
        max_gunzipped_bytes: MAX_GUNZIPPED_BYTES,
        max_gzip_nesting: MAX_GZIP_NESTING,
        max_prolog_bytes: MAX_PROLOG_BYTES,
        max_cbz_pages: MAX_CBZ_PAGES,
        max_comic_info_bytes: COMIC_INFO_BYTES,
        max_xps_parts: XPS_PARTS,
        max_xps_pages: XPS_PAGES,
        max_xps_elements: XPS_ELEMENTS,
        max_xps_segments: XPS_SEGMENTS,
        max_xps_glyphs: XPS_GLYPHS,
        max_xps_resource_depth: XPS_RESOURCE_DEPTH,
        max_xps_visual_depth: XPS_VISUAL_DEPTH,
        max_ocf_path_len: MAX_OCF_PATH_LEN,
        max_epub_manifest_items: EPUB_MANIFEST_ITEMS,
        max_epub_spine_items: EPUB_SPINE_ITEMS,
        max_epub_fallback_depth: EPUB_FALLBACK_DEPTH,
        max_nav_depth: NAV_DEPTH,
        max_nav_siblings: NAV_SIBLINGS,
        max_unpacked_face: MAX_UNPACKED_FACE,
        max_text_characters: TEXT_CHARACTERS,
        max_markdown_nesting: MARKDOWN_NESTING,
        max_markdown_reference_bytes: MARKDOWN_REFERENCE_BYTES,
        max_mail_parts: MAIL_PARTS,
        max_mail_nesting: MAIL_NESTING,
    };
}

impl Default for FormatLimits {
    fn default() -> FormatLimits {
        FormatLimits::DEFAULT
    }
}

/// What a comic is held to that is a RAR, a 7z or a tar archive
/// ([`DocumentLimits::archives`]). One that is a ZIP has [`DocumentLimits::zip`].
///
/// ```
/// use tinker_pdf::{ArchiveLimits, DocumentLimits};
///
/// let archives = ArchiveLimits { max_7z_unpacked: 64 << 20, ..ArchiveLimits::DEFAULT };
/// let limits = DocumentLimits { archives, ..DocumentLimits::default() };
/// assert!(limits.archives.max_7z_unpacked < ArchiveLimits::default().max_7z_unpacked);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArchiveLimits {
    /// Entries of a RAR archive.
    pub max_rar_entries: usize,
    /// Bytes of the header of one.
    pub max_rar_header_bytes: usize,
    /// Bytes of its name.
    pub max_rar_name_len: usize,
    /// Entries of a 7z archive.
    pub max_7z_entries: usize,
    /// Folders of one, each of entries that are packed together.
    pub max_7z_folders: usize,
    /// Coders that one folder goes through.
    pub max_7z_coders: usize,
    /// Bytes that one folder unpacks to.
    pub max_7z_unpacked: usize,
    /// Bytes of the name of one entry.
    pub max_7z_name_len: usize,
    /// Entries of a tar archive.
    pub max_tar_entries: usize,
    /// Bytes of the name of one.
    pub max_tar_name_len: usize,
}

impl ArchiveLimits {
    /// The engine's own caps.
    pub const DEFAULT: ArchiveLimits = ArchiveLimits {
        max_rar_entries: RAR_ENTRIES,
        max_rar_header_bytes: RAR_HEADER_BYTES,
        max_rar_name_len: RAR_NAME_LEN,
        max_7z_entries: SEVEN_ZIP_ENTRIES,
        max_7z_folders: SEVEN_ZIP_FOLDERS,
        max_7z_coders: SEVEN_ZIP_CODERS,
        max_7z_unpacked: SEVEN_ZIP_UNPACKED,
        max_7z_name_len: SEVEN_ZIP_NAME_LEN,
        max_tar_entries: TAR_ENTRIES,
        max_tar_name_len: TAR_NAME_LEN,
    };

    /// Those of a RAR archive.
    #[cfg(feature = "comics")]
    fn rar(&self) -> RarLimits {
        RarLimits {
            max_entries: self.max_rar_entries,
            max_header_bytes: self.max_rar_header_bytes,
            max_name_len: self.max_rar_name_len,
        }
    }

    /// Those of a 7z archive.
    #[cfg(feature = "comics")]
    fn seven_zip(&self) -> SevenZipLimits {
        SevenZipLimits {
            max_entries: self.max_7z_entries,
            max_folders: self.max_7z_folders,
            max_coders: self.max_7z_coders,
            max_unpacked: self.max_7z_unpacked,
            max_name_len: self.max_7z_name_len,
        }
    }

    /// Those of a tar archive.
    #[cfg(feature = "comics")]
    fn tar(&self) -> TarLimits {
        TarLimits {
            max_entries: self.max_tar_entries,
            max_name_len: self.max_tar_name_len,
        }
    }
}

impl Default for ArchiveLimits {
    fn default() -> ArchiveLimits {
        ArchiveLimits::DEFAULT
    }
}

/// What is held of a document that is read for what it says, and not for how it looks
/// ([`DocumentLimits::reading`]). What is past a limit is left out, and what it is left out of
/// says so.
///
/// ```
/// use tinker_pdf::{
///     Document, DocumentBuilder, DocumentLimits, ModelOptions, OpenOptions, ReadingLimits,
/// };
///
/// let mut builder = DocumentBuilder::new();
/// builder.add_page(200.0, 200.0, |page| {
///     page.fill_rect(20.0, 20.0, 50.0, 50.0, 0.0);
///     page.fill_rect(120.0, 20.0, 50.0, 50.0, 0.0);
/// });
/// let reading = ReadingLimits { max_vector_blocks: 1, ..ReadingLimits::DEFAULT };
/// let limits = DocumentLimits { reading, ..DocumentLimits::default() };
/// let options = OpenOptions::default().with_limits(limits);
/// let page = Document::open_with(builder.finish(), &options)?.page(0).expect("it has a page");
///
/// // Two blocks, and a page that has more than one is read for none.
/// let model = page.text_model(&ModelOptions::default());
/// assert_eq!((model.vectors.len(), model.warnings.len()), (0, 1));
/// # Ok::<(), tinker_pdf::OpenError>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadingLimits {
    /// Bytes of what the annotations of one page say, or those of one review.
    pub max_annotation_bytes: usize,
    /// Values that the elements of the structure tree state, all together.
    pub max_structure_values: usize,
    /// Bytes of what they say.
    pub max_structure_bytes: usize,
    /// Bytes of what is said of associated files, of one thing that has some.
    pub max_associated_file_bytes: usize,
    /// Bytes of what the output intents say.
    pub max_output_intent_bytes: usize,
    /// Bytes of what the measures of one page say.
    pub max_measure_bytes: usize,
    /// Rules of one page that tables are looked for among, and as many of its fills and of its
    /// pictures.
    pub max_table_rules: usize,
    /// Tables within one another.
    pub max_table_depth: usize,
    /// Paths of one page that are blocks of what it shows.
    pub max_vector_blocks: usize,
    /// Glyphs of one formula.
    pub max_math_glyphs: usize,
    /// Elements of one formula within one another.
    pub max_math_depth: usize,
    /// Bytes that one rule of a validation reads, for each of the file's.
    pub max_judged_multiple: u64,
    /// Bytes that the verdicts of the signatures read, for each of the file's.
    pub max_signature_work_multiple: u64,
}

impl ReadingLimits {
    /// The engine's own caps.
    pub const DEFAULT: ReadingLimits = ReadingLimits {
        max_annotation_bytes: crate::annotations::MAX_ANNOTATION_BYTES,
        max_structure_values: crate::structure::MAX_STRUCTURE_VALUES,
        max_structure_bytes: crate::structure::MAX_STRUCTURE_BYTES,
        max_associated_file_bytes: crate::associated_files::MAX_ASSOCIATED_FILE_BYTES,
        max_output_intent_bytes: crate::output_intents::MAX_OUTPUT_INTENT_BYTES,
        max_measure_bytes: crate::measure::MAX_MEASURE_BYTES,
        max_table_rules: crate::tables::MAX_TABLE_RULES,
        max_table_depth: crate::tables::MAX_TABLE_DEPTH,
        max_vector_blocks: crate::text_model::MAX_VECTOR_BLOCKS,
        max_math_glyphs: crate::math::MAX_MATH_GLYPHS,
        max_math_depth: crate::math::MAX_MATH_DEPTH,
        max_judged_multiple: crate::judged::MAX_JUDGED_MULTIPLE,
        max_signature_work_multiple: crate::verdict::MAX_SIGNATURE_WORK_MULTIPLE,
    };
}

impl Default for ReadingLimits {
    fn default() -> ReadingLimits {
        ReadingLimits::DEFAULT
    }
}

/// What the words of a document are held to where they are searched, indexed or compared
/// ([`DocumentLimits::search`]).
///
/// ```
/// use tinker_pdf::{
///     Document, DocumentLimits, IndexError, IndexOptions, OpenOptions, SearchLimits, TextIndex,
/// };
///
/// let search = SearchLimits { max_document_words: 3, ..SearchLimits::DEFAULT };
/// let limits = DocumentLimits { search, ..DocumentLimits::default() };
/// let options = OpenOptions::default().with_limits(limits);
/// let mut index = TextIndex::new(&IndexOptions::default());
/// let four = Document::open_text(b"one two three four".to_vec(), &options)?;
/// assert_eq!(index.add(&four), Err(IndexError::TooManyWords));
/// let two = Document::open_text(b"one two".to_vec(), &options)?;
/// assert!(index.add(&two).is_ok());
/// # Ok::<(), tinker_pdf::OpenError>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SearchLimits {
    /// Documents attached to one another that a search goes down.
    pub max_attachment_depth: usize,
    /// Bytes of one attached document that is searched.
    pub max_attachment_bytes: usize,
    /// Attached documents that one search reads.
    pub max_searched_attachments: usize,
    /// Words that an index takes of the document.
    pub max_document_words: usize,
    /// Words that a comparison reads of it.
    pub max_compared_words: usize,
}

impl SearchLimits {
    /// The engine's own caps.
    pub const DEFAULT: SearchLimits = SearchLimits {
        max_attachment_depth: crate::document_search::MAX_ATTACHMENT_DEPTH,
        max_attachment_bytes: crate::document_search::MAX_ATTACHMENT_BYTES,
        max_searched_attachments: crate::document_search::MAX_SEARCHED_ATTACHMENTS,
        max_document_words: crate::text_index::MAX_DOCUMENT_WORDS,
        max_compared_words: crate::compare::MAX_COMPARED_WORDS,
    };
}

impl Default for SearchLimits {
    fn default() -> SearchLimits {
        SearchLimits::DEFAULT
    }
}

/// What the artworks of a document in three dimensions are held to
/// ([`DocumentLimits::artwork`]). One past a limit is not drawn, and its page says so.
///
/// ```
/// use tinker_pdf::{ArtworkLimits, DocumentLimits};
///
/// // A quarter of what a picture may take by itself, for pages that are drawn while one waits.
/// let max_drawn_samples = ArtworkLimits::DEFAULT.max_drawn_samples / 4;
/// let artwork = ArtworkLimits { max_drawn_samples, ..ArtworkLimits::DEFAULT };
/// let limits = DocumentLimits { artwork, ..DocumentLimits::default() };
/// assert!(limits.artwork.max_drawn_samples < DocumentLimits::DEFAULT.artwork.max_drawn_samples);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArtworkLimits {
    /// Bytes of what the document says of the artworks of one page.
    pub max_artwork_bytes: usize,
    /// Places that the nodes of one scene stand at.
    pub max_instances: usize,
    /// Bytes that one picture of a scene holds.
    pub max_decoded_bytes: u64,
    /// Steps of decoding what is in one picture.
    pub max_decode_steps: u64,
    /// Samples that drawing one takes.
    pub max_drawn_samples: u64,
}

impl ArtworkLimits {
    /// The engine's own caps.
    pub const DEFAULT: ArtworkLimits = ArtworkLimits {
        max_artwork_bytes: crate::three_d::MAX_ARTWORK_BYTES,
        max_instances: MAX_INSTANCES,
        max_decoded_bytes: MAX_DECODED_BYTES,
        max_decode_steps: MAX_DECODE_STEPS,
        max_drawn_samples: MAX_DRAWN_SAMPLES,
    };
}

impl Default for ArtworkLimits {
    fn default() -> ArtworkLimits {
        ArtworkLimits::DEFAULT
    }
}

/// Those of an SVG picture, at most.
#[cfg(feature = "svg")]
const fn of_svg() -> SvgLimits {
    let mut limits = SvgLimits::DEFAULT;
    limits.max_nodes = 1 << 20;
    limits.max_segments = 1 << 24;
    limits.max_uses = 1 << 16;
    limits.max_warnings = 1 << 16;
    limits
}

/// Hands the macro `$use` every limit there is, by its group and its name, each group that is
/// a part's own with the `cfg` that it has in [`DocumentLimits`].
macro_rules! every_limit {
    ($use:ident) => {
        $use! {
            objects {
                max_nest_depth, max_name_len, max_array_len, max_dict_entries, max_warnings,
                max_xref_chain, max_xref_decoded, max_resolve_depth, max_load_depth,
                max_decoded_stream, max_filters, max_objstm_entries, max_hinted_page_objects,
            }
            model {
                max_pages, max_kids_followed_again, max_page_content, max_tree_entries,
                max_label_bytes, max_outline_bytes, max_attachment_text, max_link_areas,
                max_field_bytes, max_action_bytes, max_dash_elements, max_object_differences,
                max_moved_compared,
            }
            scripts {
                max_script_len, max_script_total, max_script_depth, max_script_tokens,
                max_script_steps, max_calc_steps, max_script_string, max_script_array,
                max_script_vars, max_calc_fields, max_script_functions,
            }
            images {
                max_png_samples, max_tiff_samples, max_bmp_samples, max_gif_samples,
                max_webp_samples, max_animation_samples,
                max_jbig2_symbols, max_jbig2_symbol_pixels, max_jbig2_symbol_page_multiple,
                max_jbig2_text_instances, max_jbig2_table_lines, max_jbig2_work_multiple,
            }
            colours {
                max_icc_tags, max_icc_bytes, max_named_colours, max_clut_entries,
                max_mpe_elements, max_calc_operations, max_calc_stack, max_calc_depth,
                max_calc_temporaries, max_calc_work, max_spectral_steps, max_ps_tokens,
                max_ps_depth,
            }
            content {
                max_form_depth, max_group_runs, max_path_segments, max_operands,
                max_object_bytes,
            }
            drawing {
                max_page_pixels, max_plate_bytes, max_display_list_bytes, max_pattern_depth,
                max_mesh_vertices, max_mesh_patches, max_mesh_triangles, max_mesh_work,
            }
            formats {
                max_synthesised_pdf, max_gunzipped_bytes, max_gzip_nesting, max_prolog_bytes,
                max_cbz_pages, max_comic_info_bytes, max_xps_parts, max_xps_pages,
                max_xps_elements, max_xps_segments, max_xps_glyphs, max_xps_resource_depth,
                max_xps_visual_depth, max_ocf_path_len, max_epub_manifest_items,
                max_epub_spine_items, max_epub_fallback_depth, max_nav_depth, max_nav_siblings,
                max_unpacked_face, max_text_characters, max_markdown_nesting,
                max_markdown_reference_bytes, max_mail_parts, max_mail_nesting,
            }
            zip { max_entries, max_entry_bytes, max_inflated_total, max_name_len }
            archives {
                max_rar_entries, max_rar_header_bytes, max_rar_name_len, max_7z_entries,
                max_7z_folders, max_7z_coders, max_7z_unpacked, max_7z_name_len,
                max_tar_entries, max_tar_name_len,
            }
            xml {
                max_depth, max_attributes, max_name_len, max_tokens,
                max_html_active_formatting, max_html_clone_bytes,
            }
            #[cfg(feature = "html")]
            css {
                max_bytes, max_tokens, max_rules, max_declarations, max_selector_parts,
                max_import_depth, max_elements, max_matches, max_shadows, max_feature_settings,
                max_gradient_stops,
            }
            #[cfg(feature = "html")]
            layout {
                max_depth, max_boxes, max_break_work, max_layout_work, max_pages,
                max_embedding_depth, max_math_assembly_glyphs,
            }
            #[cfg(feature = "svg")]
            svg { max_depth, max_nodes, max_segments, max_uses, max_warnings }
            reading {
                max_annotation_bytes, max_structure_values, max_structure_bytes,
                max_associated_file_bytes, max_output_intent_bytes, max_measure_bytes,
                max_table_rules, max_table_depth, max_vector_blocks, max_math_glyphs,
                max_math_depth, max_judged_multiple, max_signature_work_multiple,
            }
            search {
                max_attachment_depth, max_attachment_bytes, max_searched_attachments,
                max_document_words, max_compared_words,
            }
            artwork {
                max_artwork_bytes, max_instances, max_decoded_bytes, max_decode_steps,
                max_drawn_samples,
            }
        }
    };
}

impl DocumentLimits {
    /// The engine's own caps, which is what [`Default`] hands back.
    pub const DEFAULT: DocumentLimits = DocumentLimits {
        objects: ObjectLimits::DEFAULT,
        model: ModelLimits::DEFAULT,
        scripts: ScriptLimits::DEFAULT,
        images: ImageLimits::DEFAULT,
        colours: ColourLimits::DEFAULT,
        content: ContentLimits::DEFAULT,
        drawing: DrawingLimits::DEFAULT,
        formats: FormatLimits::DEFAULT,
        zip: ZipLimits::DEFAULT,
        archives: ArchiveLimits::DEFAULT,
        xml: XmlLimits::DEFAULT,
        #[cfg(feature = "html")]
        css: CssLimits::DEFAULT,
        #[cfg(feature = "html")]
        layout: BoxLayoutLimits::DEFAULT,
        #[cfg(feature = "svg")]
        svg: SvgLimits::DEFAULT,
        reading: ReadingLimits::DEFAULT,
        search: SearchLimits::DEFAULT,
        artwork: ArtworkLimits::DEFAULT,
    };

    /// The most that each may be.
    ///
    /// One that bounds how far something nests is no higher than its default where what goes
    /// down it calls itself, since that is what the smallest stack of a thread has room for.
    /// One that bounds what is held in memory at once comes to no more than a gigabyte, which a
    /// 32-bit target can hand out, and one that bounds work to no more than some seconds of it
    /// for each time that it is done.
    #[must_use]
    pub const fn ceilings() -> DocumentLimits {
        DocumentLimits {
            objects: ObjectLimits {
                max_nest_depth: 256,
                max_name_len: 1 << 16,
                max_array_len: 1 << 20,
                max_dict_entries: 1 << 15,
                max_warnings: 1 << 20,
                max_xref_chain: 1 << 16,
                max_xref_decoded: 8 << 30,
                max_resolve_depth: 32,
                max_load_depth: 64,
                max_decoded_stream: 1 << 30,
                max_filters: 64,
                max_objstm_entries: 1 << 24,
                max_hinted_page_objects: 1 << 20,
            },
            model: ModelLimits {
                max_pages: 1 << 22,
                max_kids_followed_again: 1 << 22,
                max_page_content: 1 << 30,
                max_tree_entries: 1 << 21,
                max_label_bytes: 1 << 30,
                max_outline_bytes: 1 << 30,
                max_attachment_text: 1 << 30,
                max_link_areas: 1 << 23,
                max_field_bytes: 1 << 30,
                max_action_bytes: 1 << 30,
                max_dash_elements: 1 << 16,
                max_object_differences: 1 << 16,
                max_moved_compared: 4 << 30,
            },
            scripts: ScriptLimits {
                max_script_len: 1 << 20,
                max_script_total: 64 << 20,
                max_script_depth: 32,
                max_script_tokens: 1 << 18,
                max_script_steps: 1 << 24,
                max_calc_steps: 1 << 26,
                max_script_string: 1 << 20,
                max_script_array: 1 << 16,
                max_script_vars: 1 << 12,
                max_calc_fields: 1 << 16,
                max_script_functions: 1 << 12,
            },
            images: ImageLimits {
                max_png_samples: 1 << 28,
                max_tiff_samples: 1 << 28,
                max_bmp_samples: 1 << 28,
                max_gif_samples: 1 << 28,
                max_webp_samples: 1 << 28,
                max_animation_samples: 1 << 33,
                max_jbig2_symbols: 1 << 20,
                max_jbig2_symbol_pixels: 1 << 30,
                max_jbig2_symbol_page_multiple: 64,
                max_jbig2_text_instances: 1 << 26,
                max_jbig2_table_lines: 1 << 16,
                max_jbig2_work_multiple: 256,
            },
            colours: ColourLimits {
                max_icc_tags: 1 << 16,
                max_icc_bytes: 128 << 20,
                max_named_colours: 1 << 20,
                max_clut_entries: 1 << 25,
                max_mpe_elements: 256,
                max_calc_operations: 1 << 20,
                max_calc_stack: 65_535,
                max_calc_depth: 16,
                max_calc_temporaries: 131_071,
                max_calc_work: 1 << 29,
                max_spectral_steps: 65_535,
                max_ps_tokens: 1 << 20,
                max_ps_depth: 32,
            },
            content: ContentLimits {
                max_form_depth: 16,
                max_group_runs: 2_000,
                max_path_segments: 1 << 20,
                max_operands: 1 << 16,
                max_object_bytes: 1 << 30,
            },
            drawing: DrawingLimits {
                max_page_pixels: 1 << 28,
                max_plate_bytes: 1 << 30,
                max_display_list_bytes: 1 << 30,
                max_pattern_depth: 4,
                max_mesh_vertices: 1 << 22,
                max_mesh_patches: 1 << 18,
                max_mesh_triangles: 1 << 22,
                max_mesh_work: 1 << 30,
            },
            formats: FormatLimits {
                max_synthesised_pdf: 1 << 30,
                max_gunzipped_bytes: 1 << 30,
                max_gzip_nesting: 16,
                max_prolog_bytes: 64 << 20,
                max_cbz_pages: 1 << 16,
                max_comic_info_bytes: 16 << 20,
                max_xps_parts: 1 << 17,
                max_xps_pages: 1 << 16,
                max_xps_elements: 1 << 24,
                max_xps_segments: 1 << 26,
                max_xps_glyphs: 1 << 25,
                max_xps_resource_depth: 16,
                max_xps_visual_depth: 8,
                max_ocf_path_len: 65_535,
                max_epub_manifest_items: 1 << 16,
                max_epub_spine_items: 1 << 16,
                max_epub_fallback_depth: 64,
                max_nav_depth: 8,
                max_nav_siblings: 1 << 16,
                max_unpacked_face: 256 << 20,
                max_text_characters: 64_000_000,
                max_markdown_nesting: 100,
                max_markdown_reference_bytes: 16 << 20,
                max_mail_parts: 1 << 14,
                max_mail_nesting: 32,
            },
            zip: ZipLimits {
                max_entries: 1 << 17,
                max_entry_bytes: 1 << 30,
                max_inflated_total: 2 << 30,
                max_name_len: 65_535,
            },
            archives: ArchiveLimits {
                max_rar_entries: 1 << 17,
                max_rar_header_bytes: 2 << 20,
                max_rar_name_len: 65_535,
                max_7z_entries: 1 << 17,
                max_7z_folders: 1 << 17,
                max_7z_coders: 32,
                max_7z_unpacked: 1 << 30,
                max_7z_name_len: 65_535,
                max_tar_entries: 1 << 17,
                max_tar_name_len: 65_535,
            },
            xml: XmlLimits {
                max_depth: 256,
                max_attributes: 1 << 12,
                max_name_len: 1 << 16,
                max_tokens: 1 << 23,
                max_html_active_formatting: 1 << 13,
                max_html_clone_bytes: 1 << 30,
            },
            #[cfg(feature = "html")]
            css: CssLimits {
                max_bytes: 128 << 20,
                max_tokens: 16_000_000,
                max_rules: 1 << 18,
                max_declarations: 1 << 20,
                max_selector_parts: 64,
                max_import_depth: 8,
                max_elements: 1 << 20,
                max_matches: 1 << 28,
                max_shadows: 256,
                max_feature_settings: 256,
                max_gradient_stops: 256,
            },
            #[cfg(feature = "html")]
            layout: BoxLayoutLimits {
                max_depth: 256,
                max_boxes: 1 << 22,
                max_break_work: 1 << 28,
                max_layout_work: 1 << 30,
                max_pages: 1 << 20,
                max_embedding_depth: 125,
                max_math_assembly_glyphs: 1 << 14,
            },
            #[cfg(feature = "svg")]
            svg: of_svg(),
            reading: ReadingLimits {
                max_annotation_bytes: 1 << 30,
                max_structure_values: 1 << 23,
                max_structure_bytes: 1 << 30,
                max_associated_file_bytes: 1 << 30,
                max_output_intent_bytes: 1 << 30,
                max_measure_bytes: 1 << 30,
                max_table_rules: 1 << 16,
                max_table_depth: 8,
                max_vector_blocks: 1 << 16,
                max_math_glyphs: 1 << 14,
                max_math_depth: 128,
                max_judged_multiple: 1 << 10,
                max_signature_work_multiple: 1 << 10,
            },
            search: SearchLimits {
                max_attachment_depth: 16,
                max_attachment_bytes: 1 << 30,
                max_searched_attachments: 1 << 16,
                max_document_words: 1 << 23,
                max_compared_words: 1 << 22,
            },
            artwork: ArtworkLimits {
                max_artwork_bytes: 1 << 30,
                max_instances: 1 << 22,
                max_decoded_bytes: 1 << 30,
                max_decode_steps: 1 << 30,
                max_drawn_samples: 1 << 34,
            },
        }
    }

    /// These, where none is past the most that it may be.
    pub(crate) fn checked(&self) -> Result<(), LimitRefusal> {
        let most = DocumentLimits::ceilings();
        /// Each limit by its name, with what is asked and the most that may be.
        macro_rules! asked {
            ($($(#[$part:meta])? $group:ident { $($field:ident),+ $(,)? })+) => {
                [$($(#[$part])? &[$((
                    concat!(stringify!($group), ".", stringify!($field)),
                    self.$group.$field as u64,
                    most.$group.$field as u64,
                )),+]),+]
            };
        }
        let groups: &[&[(&'static str, u64, u64)]] = &every_limit!(asked);
        let mut each = groups.iter().copied().flatten();
        match each.find(|(_, asked, ceiling)| asked > ceiling) {
            Some((limit, asked, ceiling)) => Err(LimitRefusal {
                limit,
                asked: *asked,
                ceiling: *ceiling,
            }),
            None => Ok(()),
        }
    }

    /// These as an editor of the document reads it by: no less than the engine's own caps,
    /// since it leaves as it is whatever it is not shown, and that may be a text under a
    /// redaction.
    fn of_an_editor(&self) -> DocumentLimits {
        let (own, mut limits) = (DocumentLimits::DEFAULT, *self);
        macro_rules! raised {
            ($($(#[$part:meta])? $group:ident { $($field:ident),+ $(,)? })+) => {
                $($(#[$part])? {
                    $(limits.$group.$field = limits.$group.$field.max(own.$group.$field);)+
                })+
            };
        }
        every_limit!(raised);
        // But for what is run or drawn for whoever has the editor, and for what an editor
        // only tells of: what is past one of these is told, and nothing is written for it.
        limits.scripts = self.scripts;
        limits.drawing = self.drawing;
        limits.artwork = self.artwork;
        limits.model.max_link_areas = self.model.max_link_areas;
        limits.content.max_object_bytes = self.content.max_object_bytes;
        limits
    }

    /// Those of a comic.
    pub(crate) fn comics(&self) -> crate::cbz::Limits {
        crate::cbz::Limits {
            max_pages: self.formats.max_cbz_pages,
            max_synthesised: self.formats.max_synthesised_pdf,
            #[cfg(feature = "comics")]
            max_info_bytes: self.formats.max_comic_info_bytes,
            zip: self.zip,
            #[cfg(feature = "comics")]
            rar: self.archives.rar(),
            #[cfg(feature = "comics")]
            sevenz: self.archives.seven_zip(),
            #[cfg(feature = "comics")]
            tar: self.archives.tar(),
            #[cfg(feature = "comics")]
            xml: self.xml,
            images: self.images,
        }
    }

    /// Those of a fixed document.
    #[cfg(feature = "xps")]
    pub(crate) fn fixed_documents(&self) -> crate::xps::Limits {
        crate::xps::Limits {
            max_parts: self.formats.max_xps_parts,
            max_pages: self.formats.max_xps_pages,
            max_elements: self.formats.max_xps_elements,
            max_segments: self.formats.max_xps_segments,
            max_glyphs: self.formats.max_xps_glyphs,
            max_resource_depth: self.formats.max_xps_resource_depth,
            max_visual_depth: self.formats.max_xps_visual_depth,
            max_synthesised: self.formats.max_synthesised_pdf,
            xml: self.xml,
            zip_name_len: self.zip.max_name_len,
            images: self.images,
            colours: self.colours,
        }
    }

    /// Those of a text of so many characters, which its lines are the work of: where a caller
    /// lets no less be broken into lines than the engine does, a text is held to
    /// [`FormatLimits::max_text_characters`] alone.
    #[cfg(feature = "text")]
    pub(crate) fn texts(&self, characters: usize) -> crate::epub::Limits {
        let mut limits = self.books();
        let most = &mut limits.layout.max_break_work;
        if *most >= BoxLayoutLimits::DEFAULT.max_break_work {
            *most = characters.max(*most);
        }
        limits
    }

    /// Those of a book, and of whatever else is laid out as one.
    #[cfg(feature = "html")]
    pub(crate) fn books(&self) -> crate::epub::Limits {
        crate::epub::Limits {
            max_path_len: self.formats.max_ocf_path_len,
            max_manifest_items: self.formats.max_epub_manifest_items,
            max_spine_items: self.formats.max_epub_spine_items,
            max_fallback_depth: self.formats.max_epub_fallback_depth,
            #[cfg(feature = "epub")]
            max_nav_depth: self.formats.max_nav_depth,
            #[cfg(feature = "epub")]
            max_nav_siblings: self.formats.max_nav_siblings,
            max_unpacked_face: self.formats.max_unpacked_face,
            max_entry_bytes: self.zip.max_entry_bytes,
            max_synthesised: self.formats.max_synthesised_pdf,
            xml: self.xml,
            css: self.css,
            layout: self.layout,
            #[cfg(feature = "svg")]
            svg: self.svg,
            images: self.images,
        }
    }

    /// The same as a document carries it, and as an editor of the document reads it by.
    pub(crate) fn held(&self) -> Held {
        let carried = |limits: &DocumentLimits| {
            let held = Held::new(limits.objects, limits.model, limits.scripts);
            held.with_above(Arc::new(*limits))
        };
        let (held, edited) = (carried(self), self.of_an_editor());
        match edited == *self {
            true => held,
            false => held.with_edited(carried(&edited)),
        }
    }
}

impl Default for DocumentLimits {
    fn default() -> DocumentLimits {
        DocumentLimits::DEFAULT
    }
}

/// What `document` is held to: what it was opened under, and the engine's own caps where who
/// opened it said nothing of them.
pub(crate) fn of(document: &CosDocument) -> &DocumentLimits {
    let said = document.limits().above();
    said.unwrap_or(&DocumentLimits::DEFAULT)
}

/// A limit that was asked past the most that it may be ([`crate::OpenError::Limit`]).
///
/// Remedy: ask for the ceiling, or for less, by [`DocumentLimits::ceilings`].
///
/// ```
/// use tinker_pdf::{Document, DocumentLimits, LimitRefusal, OpenError, OpenOptions};
///
/// let most = DocumentLimits::ceilings().content.max_form_depth;
/// let mut limits = DocumentLimits::default();
/// limits.content.max_form_depth = most + 1;
/// let options = OpenOptions::default().with_limits(limits);
/// // Before a byte is read: these are no document.
/// let refused = Document::open_with(&b"no document"[..], &options).err();
/// let refusal = LimitRefusal {
///     limit: "content.max_form_depth",
///     asked: u64::from(most) + 1,
///     ceiling: u64::from(most),
/// };
/// assert_eq!(refused, Some(OpenError::Limit(refusal)));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LimitRefusal {
    /// Which one, by its place in [`DocumentLimits`]: `objects.max_decoded_stream`.
    pub limit: &'static str,
    /// What was asked.
    pub asked: u64,
    /// The most that it may be ([`DocumentLimits::ceilings`]).
    pub ceiling: u64,
}

impl core::fmt::Display for LimitRefusal {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let LimitRefusal {
            limit,
            asked,
            ceiling,
        } = self;
        write!(
            f,
            "{limit} was set to {asked}, and may be {ceiling} at most"
        )
    }
}

impl std::error::Error for LimitRefusal {}
