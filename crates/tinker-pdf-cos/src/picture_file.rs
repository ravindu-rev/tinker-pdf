//! A picture file, whichever of the formats this engine reads it is, and each of
//! its pictures as an image of a document being built.
//!
//! What a file is, its first bytes say: a name is only what someone called it.
//! It has one picture, or, where it is a TIFF, one for each of its directories
//! that is a page, or, where it is a JBIG2 file, one for each page of its.
//!
//! Each picture goes in as its own coded bytes where a PDF filter reads them,
//! and is decoded and deflated, which loses nothing, where none does. The module
//! of each format says which are which: [`crate::jpeg_image`],
//! [`crate::jpx_image`], [`crate::jbig2_image`], [`crate::png_image`],
//! [`crate::tiff_image`], and [`crate::jxr_image`], [`crate::gif_image`],
//! [`crate::webp_image`] and [`crate::bmp_image`], whose codings no filter reads.

use core::fmt;
use std::borrow::Cow;

use tinker_pdf_filters::{picture_shown, tiff_directories_left, JpegError, Limits, PictureShown};

use crate::bmp_embed::bmp_image;
use crate::build::ImageData;
use crate::gif_embed::gif_image;
use crate::jbig2_embed::{jbig2_image, Jbig2ImageData, Jbig2PageData};
use crate::jpeg_embed::{jpeg_image, JpegImageData, JpegRoute};
use crate::jpx_embed::{jpx_image, JpxImageData, JpxRoute};
use crate::jxr_embed::{jxr_image, JxrImageData};
use crate::limits::MAX_DECODED_STREAM;
use crate::png_embed::{png_image, PngImageData, PngRoute};
use crate::raster_embed::RasterImageData;
use crate::tiff_embed::{
    tiff_image_directory, tiff_pages, tiff_reads_whole, TiffImageData, TiffRoute,
};
use crate::webp_embed::webp_image;

/// The format of a picture file.
///
/// ```
/// # use tinker_pdf_cos::PictureFormat;
/// # let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats");
/// // Which files of a folder are pictures, by how they begin and not by what they are called.
/// let format = |name: &str| -> std::io::Result<Option<PictureFormat>> {
///     Ok(PictureFormat::of(&std::fs::read(format!("{folder}/{name}"))?))
/// };
/// assert_eq!(format("picture.png")?, Some(PictureFormat::Png));
/// assert_eq!(format("notes.md")?, None);
/// # Ok::<(), std::io::Error>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum PictureFormat {
    /// JPEG (ITU-T T.81).
    Jpeg,
    /// A JPEG 2000 file, or a bare codestream (ITU-T T.800).
    Jpeg2000,
    /// A JBIG2 file (ITU-T T.88 Annex D).
    Jbig2,
    /// PNG.
    Png,
    /// TIFF 6.0, or a BigTIFF.
    Tiff,
    /// JPEG XR (ITU-T T.832 Annex A).
    JpegXr,
    /// GIF.
    Gif,
    /// WebP.
    WebP,
    /// A Windows bitmap.
    Bmp,
}

impl PictureFormat {
    /// The format of the file that `bytes` begin, or `None` where they begin
    /// none there is a reader for.
    #[must_use]
    pub fn of(bytes: &[u8]) -> Option<PictureFormat> {
        const STARTS: [(&[u8], PictureFormat); 13] = [
            (&[0xFF, 0xD8, 0xFF], PictureFormat::Jpeg),
            (b"\0\0\0\x0CjP  \r\n\x87\n", PictureFormat::Jpeg2000),
            (&[0xFF, 0x4F, 0xFF, 0x51], PictureFormat::Jpeg2000),
            (b"\x97JB2\r\n\x1a\n", PictureFormat::Jbig2),
            (b"\x89PNG\r\n\x1a\n", PictureFormat::Png),
            (b"II*\0", PictureFormat::Tiff),
            (b"MM\0*", PictureFormat::Tiff),
            (b"II+\0", PictureFormat::Tiff),
            (b"MM\0+", PictureFormat::Tiff),
            (b"II\xBC\x01", PictureFormat::JpegXr),
            (b"GIF87a", PictureFormat::Gif),
            (b"GIF89a", PictureFormat::Gif),
            (b"BM", PictureFormat::Bmp),
        ];
        if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
            return Some(PictureFormat::WebP);
        }
        let start = STARTS.iter().find(|(start, _)| bytes.starts_with(start));
        start.map(|(_, format)| *format)
    }
}

/// Why a file, or a picture of one, is none a document holds whole.
///
/// ```
/// # use tinker_pdf_cos::{PictureError, PictureFile};
/// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/picture.png");
/// # let bytes = std::fs::read(file)?;
/// assert_eq!(PictureFile::read(b"GPS").err(), Some(PictureError::UnknownFormat));
/// let file = PictureFile::read(&bytes)?;
/// assert_eq!(file.picture(1).err(), Some(PictureError::NoPicture));
/// // The same file with its second half missing: it opens, and its picture does not.
/// let half = PictureFile::read(&bytes[..bytes.len() / 2])?;
/// assert!(half.picture(0).is_err());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PictureError {
    /// Its first bytes are those of no format there is a reader for.
    ///
    /// Remedy: give a picture of a format that is read: JPEG, PNG, JPEG 2000,
    /// JPEG XR, WebP, GIF, BMP, TIFF, PNM or JBIG2.
    UnknownFormat,
    /// The file has no picture of that number.
    ///
    /// Remedy: ask for a picture that the file has. Pictures count from 0.
    NoPicture,
    /// The file ends before the picture does, or some of the picture does not
    /// read.
    ///
    /// Remedy: get a whole copy of the file.
    Damaged,
    /// The picture does not read, or is of a kind that no document holds.
    ///
    /// Remedy: write the picture anew in a common form, such as PNG with 8 bits
    /// a sample.
    Refused {
        /// The file's format.
        format: PictureFormat,
        /// What its reader says of it.
        reason: String,
    },
}

impl fmt::Display for PictureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            PictureError::UnknownFormat => {
                "its first bytes are those of no image format there is a reader for"
            }
            PictureError::NoPicture => "it has no picture of that number",
            PictureError::Damaged => "it is damaged, and some of the picture is missing",
            PictureError::Refused { reason, .. } => reason,
        })
    }
}

impl core::error::Error for PictureError {}

/// A picture file opened: how many pictures it has, and each of them when it is
/// asked for.
///
/// Nothing is decoded before a picture is, so that a file of many costs one at a
/// time.
#[derive(Clone, Debug)]
pub struct PictureFile<'a> {
    bytes: Cow<'a, [u8]>,
    format: PictureFormat,
    pictures: Pictures,
    limits: Limits,
}

/// Where the pictures of a file are.
#[derive(Clone, Debug)]
enum Pictures {
    /// The file is one.
    One,
    /// The TIFF directories that are pages.
    Directories(Vec<usize>),
    /// The pages of a JBIG2 file.
    Pages(Jbig2ImageData),
}

impl<'a> PictureFile<'a> {
    /// Opens the file that `bytes` are.
    ///
    /// # Errors
    /// [`PictureError::UnknownFormat`], and [`PictureError::Refused`] for a JBIG2
    /// file that does not come apart into its pages. Whatever else is wrong with
    /// a picture is said where it is asked for.
    pub fn read(bytes: &'a [u8]) -> Result<PictureFile<'a>, PictureError> {
        PictureFile::open(Cow::Borrowed(bytes))
    }

    /// The same of a file it holds itself, for one that is to outlive whoever
    /// read it.
    ///
    /// ```
    /// # use tinker_pdf_cos::{PictureFile, PictureFormat};
    /// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/picture.png");
    /// /// A picture for as long as it is needed, from wherever the bytes came.
    /// fn taken(bytes: Vec<u8>) -> Result<PictureFile<'static>, Box<dyn std::error::Error>> {
    ///     // No more of it than a megabyte is ever decoded.
    ///     Ok(PictureFile::read_owned(bytes)?.within(1 << 20))
    /// }
    /// let file = taken(std::fs::read(file)?)?;
    /// assert_eq!((file.format(), file.pictures()), (PictureFormat::Png, 1));
    /// assert_eq!(file.picture(0)?.size(), (48, 32));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    /// As [`PictureFile::read`].
    pub fn read_owned(bytes: Vec<u8>) -> Result<PictureFile<'static>, PictureError> {
        PictureFile::open(Cow::Owned(bytes))
    }

    fn open(bytes: Cow<'a, [u8]>) -> Result<PictureFile<'a>, PictureError> {
        let format = PictureFormat::of(&bytes).ok_or(PictureError::UnknownFormat)?;
        let pictures = match format {
            PictureFormat::Tiff => Pictures::Directories(tiff_pages(&bytes)),
            PictureFormat::Jbig2 => Pictures::Pages(jbig2_image(&bytes).map_err(of(format))?),
            _ => Pictures::One,
        };
        Ok(PictureFile {
            bytes,
            format,
            pictures,
            limits: Limits::new(MAX_DECODED_STREAM),
        })
    }

    /// Has a picture be decoded to `most` bytes at the most, where nothing said
    /// is [`crate::limits::MAX_DECODED_STREAM`].
    ///
    /// One that is larger is refused where a document would hold its samples, and
    /// goes in unread where it would hold the file's own bytes: nothing says of it
    /// then that it is whole.
    #[must_use]
    pub const fn within(mut self, most: usize) -> PictureFile<'a> {
        self.limits = Limits::new(most);
        self
    }

    /// The file's format.
    #[must_use]
    pub const fn format(&self) -> PictureFormat {
        self.format
    }

    /// How many pictures it has, which is one or more.
    #[must_use]
    pub fn pictures(&self) -> usize {
        match &self.pictures {
            Pictures::One => 1,
            Pictures::Directories(directories) => directories.len(),
            Pictures::Pages(file) => file.pages(),
        }
    }

    /// How many directories a TIFF has past the first sixty-four, which are the
    /// most that are read of one file: what they show is none of its
    /// [`pictures`](PictureFile::pictures). No more than 65,536 are counted, and
    /// a file of every other format has none.
    ///
    /// ```
    /// # // A TIFF of 70 pages, each a dot.
    /// # let mut scans = [&b"II*\0"[..], &12u32.to_le_bytes(), &[0xFF, 0, 0, 0]].concat();
    /// # for page in 1..=70 {
    /// #     scans.extend(7u16.to_le_bytes());
    /// #     for (tag, value) in
    /// #         [(256, 1), (257, 1), (259, 1), (262, 1), (273, 8), (278, 1), (279, 1u32)]
    /// #     {
    /// #         scans.extend(u16::to_le_bytes(tag));
    /// #         scans.extend([4, 0, 1, 0, 0, 0]);
    /// #         scans.extend(value.to_le_bytes());
    /// #     }
    /// #     let next = if page == 70 { 0 } else { scans.len() as u32 + 4 };
    /// #     scans.extend(next.to_le_bytes());
    /// # }
    /// use tinker_pdf_cos::{DocumentBuilder, ImagePages, PictureFile};
    ///
    /// // A file of 70 scanned pages.
    /// let file = PictureFile::read(&scans)?;
    /// # let own = ImagePages { dpi: 1.0, ..ImagePages::default() };
    /// let made = DocumentBuilder::new().add_image_pages(&file, &own)?;
    /// // Six of them are in no document that is made of it, and the caller can say so.
    /// assert_eq!((made, file.left_out()), (64, 6));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn left_out(&self) -> usize {
        match self.format {
            PictureFormat::Tiff => tiff_directories_left(&self.bytes),
            _ => 0,
        }
    }

    /// Picture `index`, the first being 0, for a document to hold.
    ///
    /// # Errors
    /// [`PictureError`], for one that does not read whole or that no document
    /// holds.
    pub fn picture(&self, index: usize) -> Result<Picture, PictureError> {
        if index >= self.pictures() {
            return Err(PictureError::NoPicture);
        }
        let (bytes, format, limits) = (&*self.bytes, self.format, &self.limits);
        let mut shown = picture_shown(bytes);
        let (held, complete) = match (&self.pictures, format) {
            (Pictures::Pages(file), _) => {
                let page = file.page(index, limits).map_err(of(format))?;
                shown = page.shown();
                (Held::Jbig2(page), true)
            }
            (Pictures::Directories(directories), _) => {
                let directory = *directories.get(index).ok_or(PictureError::NoPicture)?;
                let tiff = tiff_image_directory(bytes, directory, limits).map_err(of(format))?;
                let read = matches!(
                    tiff.route(),
                    TiffRoute::Joined | TiffRoute::Recoded | TiffRoute::Decoded
                );
                let complete = tiff.complete()
                    && (read || tiff_reads_whole(bytes, directory, limits).map_err(of(format))?);
                // Each directory has tags of its own.
                shown = tiff.shown();
                (Held::Tiff(tiff), complete)
            }
            (Pictures::One, PictureFormat::Jpeg) => {
                let jpeg = jpeg_image(bytes, limits).map_err(|error| match error {
                    JpegError::Truncated => PictureError::Damaged,
                    error => PictureError::Refused {
                        format,
                        reason: format!("it is a JPEG that no document holds: {error}"),
                    },
                })?;
                let complete = jpeg.complete();
                (Held::Jpeg(jpeg), complete)
            }
            (Pictures::One, PictureFormat::Jpeg2000) => {
                let jpx = jpx_image(bytes, limits).map_err(of(format))?;
                let complete = jpx.complete();
                (Held::Jpx(jpx), complete)
            }
            (Pictures::One, PictureFormat::JpegXr) => {
                let jxr = jxr_image(bytes, limits).map_err(of(format))?;
                let complete = jxr.complete();
                // Its samples are in the order they are shown in already.
                shown = PictureShown {
                    orientation: None,
                    resolution: jxr.resolution(),
                };
                (Held::Jxr(jxr), complete)
            }
            (Pictures::One, PictureFormat::Gif) => {
                raster(gif_image(bytes, limits).map_err(of(format))?)
            }
            (Pictures::One, PictureFormat::WebP) => {
                raster(webp_image(bytes, limits).map_err(of(format))?)
            }
            (Pictures::One, PictureFormat::Bmp) => {
                raster(bmp_image(bytes, limits).map_err(of(format))?)
            }
            // The two that have pictures of their own are above.
            (Pictures::One, PictureFormat::Png | PictureFormat::Tiff | PictureFormat::Jbig2) => {
                let png = png_image(bytes, limits).map_err(of(format))?;
                let complete = png.complete();
                (Held::Png(png), complete)
            }
        };
        if !complete {
            return Err(PictureError::Damaged);
        }
        let picture = Picture { held, shown };
        match picture.image() {
            ImageData::Compressed(held) if !held.holds_together() => Err(PictureError::Refused {
                format,
                reason: "what it says of its colours or its samples is no image's".to_owned(),
            }),
            _ => Ok(picture),
        }
    }
}

/// What a reader of a file of `format` said of it, as [`PictureError`] has it.
fn of<E: fmt::Display>(format: PictureFormat) -> impl Fn(E) -> PictureError {
    move |error| PictureError::Refused {
        format,
        reason: error.to_string(),
    }
}

/// A decoded GIF, WebP or BMP, and whether nothing of it is missing.
fn raster(raster: RasterImageData) -> (Held, bool) {
    let complete = raster.complete();
    (Held::Raster(raster), complete)
}

/// One picture of a [`PictureFile`], whole, as [`crate::DocumentBuilder::add_image`]
/// takes one.
///
/// ```
/// # use tinker_pdf_cos::{DocumentBuilder, Picture, PictureFile};
/// # let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/formats/picture.png");
/// # let bytes = std::fs::read(file)?;
/// let picture: Picture = PictureFile::read(&bytes)?.picture(0)?;
/// let mut builder = DocumentBuilder::new();
/// assert!(builder.add_image(b"Im", &picture.image()));
/// // The way up it is to be shown, where its file says one.
/// if let Some(orientation) = picture.shown().orientation {
///     builder.orient_image(b"Im", orientation);
/// }
/// let (width, height) = picture.size();
/// let (width, height) = (f64::from(width), f64::from(height));
/// builder.add_page(width, height, |page| page.image(b"Im", 0.0, 0.0, width, height));
/// // It is in the document as the file has it, and nothing of it was coded again.
/// assert!(picture.passed_through());
/// # assert!(!builder.finish().is_empty());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct Picture {
    held: Held,
    shown: PictureShown,
}

/// What each format's module makes of a picture.
enum Held {
    Jpeg(JpegImageData),
    Jpx(JpxImageData),
    Jbig2(Jbig2PageData),
    Png(PngImageData),
    Tiff(TiffImageData),
    Jxr(JxrImageData),
    /// A GIF, a WebP or a BMP.
    Raster(RasterImageData),
}

impl Picture {
    /// What to hand [`crate::DocumentBuilder::add_image`].
    #[must_use]
    pub fn image(&self) -> ImageData<'_> {
        match &self.held {
            Held::Jpeg(jpeg) => jpeg.image(),
            Held::Jpx(jpx) => jpx.image(),
            Held::Jbig2(page) => page.image(),
            Held::Png(png) => png.image(),
            Held::Tiff(tiff) => tiff.image(),
            Held::Jxr(jxr) => jxr.image(),
            Held::Raster(raster) => raster.image(),
        }
    }

    /// The width and the height of the samples of [`Picture::image`], in pixels.
    /// One whose orientation exchanges them is shown the other way about.
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        match &self.held {
            Held::Jpeg(jpeg) => (jpeg.width(), jpeg.height()),
            Held::Jpx(jpx) => (jpx.width(), jpx.height()),
            Held::Jbig2(page) => (page.width(), page.height()),
            Held::Png(png) => (png.width(), png.height()),
            Held::Tiff(tiff) => (tiff.width(), tiff.height()),
            Held::Jxr(jxr) => (jxr.width(), jxr.height()),
            Held::Raster(raster) => (raster.width(), raster.height()),
        }
    }

    /// What the file says of how the samples of [`Picture::image`] are shown: the
    /// way up, for [`crate::DocumentBuilder::orient_image`], and the resolution.
    /// Those of a JPEG XR are the way up they are shown, whatever its file says.
    #[must_use]
    pub const fn shown(&self) -> PictureShown {
        self.shown
    }

    /// Whether the image is the file's own coded bytes, rather than its samples
    /// coded again.
    #[must_use]
    pub fn passed_through(&self) -> bool {
        match &self.held {
            Held::Jpeg(jpeg) => jpeg.route() == JpegRoute::PassedThrough,
            Held::Jpx(jpx) => jpx.route() != JpxRoute::Decoded,
            Held::Jbig2(_) => true,
            Held::Png(png) => png.route() == PngRoute::PassedThrough,
            Held::Tiff(tiff) => !matches!(tiff.route(), TiffRoute::Recoded | TiffRoute::Decoded),
            Held::Jxr(_) | Held::Raster(_) => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::{jpeg_shape, CompressedImage, ImageColorSpace};
    use crate::jbig2_embed::tests::example;
    use tinker_pdf_filters::{flate_decode, jpx_decode_request, JpxRequest};

    /// An image of each format, each written by another program but for the
    /// two of ISO 15444-1's examples.
    const JPEG: &[u8] = include_bytes!("../../tinker-pdf/tests/cbz/source/page3.jpg");
    const JP2: &[u8] = include_bytes!("../../tinker-pdf-filters/tests/jpx/c1-2.jp2");
    const CODESTREAM: &[u8] = include_bytes!("../../tinker-pdf-filters/tests/jpx/annex-j10.j2c");
    const PNG: &[u8] = include_bytes!("../../tinker-pdf/tests/cbz/source/page1.png");
    const GIF: &[u8] =
        include_bytes!("../../tinker-pdf-filters/tests/images/gif/pillow-palette-13x7.gif");
    const WEBP: &[u8] = include_bytes!(
        "../../tinker-pdf-filters/tests/images/webp/pillow-lossless-rgba-m6-96x64.webp"
    );
    const BMP: &[u8] =
        include_bytes!("../../tinker-pdf-filters/tests/images/bmp/pillow-rgb-13x7.bmp");
    const TIFF: &[u8] =
        include_bytes!("../../tinker-pdf-filters/tests/images/tiff/tifffile-cmyk-deflate-13x7.tif");
    const JXR: &[u8] = include_bytes!("../../tinker-pdf-filters/tests/jxr/bgra32.jxr");
    /// A TIFF of three pages.
    const PAGES: &[u8] =
        include_bytes!("../../tinker-pdf-filters/tests/images/tiff/tifffile-multipage.tif");

    const LIMITS: Limits = Limits::new(MAX_DECODED_STREAM);

    /// The first picture of a file.
    fn first(bytes: &[u8]) -> Result<Picture, PictureError> {
        PictureFile::read(bytes)?.picture(0)
    }

    /// Why `bytes` are no image.
    fn refused(bytes: &[u8]) -> String {
        match first(bytes) {
            Ok(_) => panic!("an image of {} bytes", bytes.len()),
            Err(error) => error.to_string(),
        }
    }

    /// The width, the height and whether there is a soft mask of what a
    /// document is given of `bytes`.
    fn held(bytes: &[u8]) -> (u32, u32, bool) {
        let picture = first(bytes).unwrap_or_else(|error| panic!("{error}"));
        let size = match picture.image() {
            ImageData::Jpeg(held) => {
                assert_eq!(held, bytes, "as it is");
                let (width, height, _) = jpeg_shape(held).expect("its header reads");
                (width, height)
            }
            ImageData::Compressed(image) => (image.width, image.height),
            ImageData::Jbig2(page) => (page.width, page.height),
            ImageData::Rgb8 { width, height, .. } | ImageData::Gray8 { width, height, .. } => {
                (width, height)
            }
        };
        assert_eq!(picture.size(), size);
        let masked = matches!(
            picture.image(),
            ImageData::Compressed(CompressedImage {
                soft_mask: Some(_),
                ..
            })
        );
        (size.0, size.1, masked)
    }

    /// **A file is what its first bytes say it is**, at its own size and with
    /// the opacity it has.
    #[test]
    fn a_file_is_of_the_format_its_first_bytes_say() {
        for (format, file, shape) in [
            ("JPEG", JPEG, (48, 96, false)),
            ("JPEG 2000", JP2, (32, 24, false)),
            ("a codestream", CODESTREAM, (1, 9, false)),
            ("PNG", PNG, (60, 80, false)),
            ("GIF", GIF, (13, 7, false)),
            ("WebP", WEBP, (96, 64, true)),
            ("BMP", BMP, (13, 7, false)),
            ("TIFF", TIFF, (13, 7, false)),
            ("JPEG XR", JXR, (48, 32, true)),
            ("JBIG2", &example(), (52, 66, false)),
        ] {
            assert_eq!(held(file), shape, "{format}");
        }
        assert!(refused(b"%PDF-1.7").contains("no image format"));
        assert!(refused(b"").contains("no image format"));
    }

    /// **What a filter reads goes in as the file's own bytes**, and what none does
    /// is decoded; and a file has the pictures it has, no more.
    #[test]
    fn a_picture_says_whether_its_own_bytes_go_in() {
        for (format, file, passed) in [
            (PictureFormat::Jpeg, JPEG, true),
            (PictureFormat::Jpeg2000, JP2, true),
            (PictureFormat::Jpeg2000, CODESTREAM, true),
            (PictureFormat::Png, PNG, true),
            (PictureFormat::Tiff, TIFF, true),
            (PictureFormat::Jbig2, &example(), true),
            (PictureFormat::Gif, GIF, false),
            (PictureFormat::WebP, WEBP, false),
            (PictureFormat::Bmp, BMP, false),
            (PictureFormat::JpegXr, JXR, false),
        ] {
            let read = PictureFile::read(file).expect("it opens");
            assert_eq!((read.format(), read.pictures()), (format, 1));
            assert_eq!(read.left_out(), 0, "{format:?}");
            let picture = read.picture(0).expect("it reads");
            assert_eq!(picture.passed_through(), passed, "{format:?}");
            let past = read.picture(1).err();
            assert_eq!(past, Some(PictureError::NoPicture), "{format:?}");
        }
        let pages = PictureFile::read(PAGES).expect("it opens");
        assert_eq!(pages.pictures(), 3);
        for page in 0..3 {
            let picture = pages.picture(page).expect("it reads");
            assert_eq!(picture.size(), (13, 7), "page {page}");
        }
    }

    /// A TIFF of so many directories, each a dot, every second of which is a small
    /// copy of the one before it where there are such.
    fn scans(directories: u32, has_copies: bool) -> Vec<u8> {
        let mut file = [&b"II*\0"[..], &12u32.to_le_bytes(), &[0xFF, 0, 0, 0]].concat();
        for at in 1..=directories {
            let copy = u32::from(has_copies && at % 2 == 0);
            file.extend(8u16.to_le_bytes());
            for (tag, value) in [
                (254, copy),
                (256, 1),
                (257, 1),
                (259, 1),
                (262, 1),
                (273, 8),
                (278, 1),
                (279, 1u32),
            ] {
                file.extend(u16::to_le_bytes(tag));
                file.extend([4, 0, 1, 0, 0, 0]);
                file.extend(value.to_le_bytes());
            }
            let next = match at == directories {
                true => 0,
                false => file.len() as u32 + 4,
            };
            file.extend(next.to_le_bytes());
        }
        file
    }

    /// **What is past the directories that are read is counted**, be it pages or
    /// the small copies of them.
    #[test]
    fn a_tiff_says_how_many_directories_are_none_of_its_pictures() {
        for (file, expected) in [
            (scans(64, false), (64, 0)),
            (scans(65, false), (64, 1)),
            (scans(200, true), (32, 136)),
        ] {
            let read = PictureFile::read(&file).expect("it opens");
            assert_eq!((read.pictures(), read.left_out()), expected);
        }
    }

    /// **A file it holds reads as one it borrows**, and does so once whoever
    /// read it is gone.
    #[test]
    fn a_file_it_holds_reads_as_one_it_borrows() {
        for file in [JPEG, PNG, TIFF, GIF, PAGES] {
            let held = PictureFile::read_owned(file.to_vec()).expect("it opens");
            let lent = PictureFile::read(file).expect("it opens");
            assert_eq!(
                (held.format(), held.pictures()),
                (lent.format(), lent.pictures())
            );
            for at in 0..held.pictures() {
                let (held, lent) = (held.picture(at), lent.picture(at));
                let (held, lent) = (held.expect("it reads"), lent.expect("it reads"));
                assert_eq!((held.size(), held.shown()), (lent.size(), lent.shown()));
            }
        }
        let refused = PictureFile::read_owned(b"plainly none".to_vec()).err();
        assert_eq!(refused, Some(PictureError::UnknownFormat));
    }

    /// **A bound is on what is decoded**: past it, what would be a picture's
    /// samples is refused, and what is its own bytes goes in unread.
    #[test]
    fn a_picture_past_the_bound_is_refused_or_goes_in_unread() {
        let picture = |file: &'static [u8]| {
            let read = PictureFile::read(file).expect("it opens");
            read.within(50).picture(0)
        };
        for file in [JPEG, TIFF] {
            assert!(picture(file).expect("it goes in").passed_through());
        }
        for file in [GIF, WEBP, BMP, JXR] {
            let refused = picture(file).err();
            assert!(matches!(refused, Some(PictureError::Refused { .. })));
        }
    }

    /// **A file cut short is none**, wherever it is cut: a document would hold
    /// a picture with some of it missing and say nothing of it.
    #[test]
    fn a_file_cut_short_is_no_image() {
        for (format, file) in [
            ("JPEG", JPEG),
            ("JPEG 2000", JP2),
            ("a codestream", CODESTREAM),
            ("PNG", PNG),
            ("GIF", GIF),
            ("WebP", WEBP),
            ("BMP", BMP),
            ("TIFF", TIFF),
            ("JPEG XR", JXR),
            ("JBIG2", &example()),
        ] {
            for quarters in 0..4 {
                let cut = &file[..file.len() * quarters / 4];
                assert!(!refused(cut).is_empty(), "{format}, {quarters} quarters");
            }
        }
        // Its header is whole, and says so of the picture.
        let cut = first(&JPEG[..JPEG.len() * 3 / 4]).err();
        assert_eq!(cut, Some(PictureError::Damaged));
    }

    /// A JPEG that is no image of a document's is refused, by what it is: a
    /// lossless one.
    #[test]
    fn a_jpeg_no_document_holds_is_refused() {
        let frame = JPEG.windows(2).position(|marker| marker == [0xFF, 0xC0]);
        let mut other = JPEG.to_vec();
        other[frame.expect("a baseline frame") + 1] = 0xC3;
        let reason = refused(&other);
        assert!(reason.contains("no document holds"), "{reason}");
    }

    /// ISO 15444-1 J.10's codestream in a file whose palette maps its samples
    /// to four channels, of which `cdef` says the fourth is `kind`: 1 for
    /// opacity, and 2 for opacity the colours are multiplied by (I.5.3.6).
    fn with_opacity(kind: u16) -> Vec<u8> {
        let boxed = |name: &[u8; 4], body: &[u8]| {
            let length = u32::try_from(body.len() + 8).expect("a small box");
            [&length.to_be_bytes()[..], name, body].concat()
        };
        let mut palette = vec![0x01, 0x00, 4, 7, 7, 7, 7];
        for entry in 0..=255u8 {
            palette.extend_from_slice(&[entry, 255 - entry, entry / 2, entry.wrapping_mul(3)]);
        }
        let columns: Vec<u8> = (0..4u8).flat_map(|column| [0, 0, 1, column]).collect();
        // How many there are, and for each its number, its type and the colour
        // it is, or 0 for the whole of them.
        let channels = [4, 0, 0, 1, 1, 0, 2, 2, 0, 3, 3, kind, 0];
        let channels: Vec<u8> = channels.into_iter().flat_map(u16::to_be_bytes).collect();
        let mut shape = [9u32.to_be_bytes(), 1u32.to_be_bytes()].concat();
        shape.extend_from_slice(&[0, 1, 7, 7, 0, 0]);
        let header = [
            boxed(b"ihdr", &shape),
            boxed(b"colr", &[1, 0, 0, 0, 0, 0, 16]),
            boxed(b"pclr", &palette),
            boxed(b"cmap", &columns),
            boxed(b"cdef", &channels),
        ]
        .concat();
        [
            boxed(b"jP  ", b"\r\n\x87\n"),
            boxed(b"ftyp", b"jp2 \0\0\0\0jp2 "),
            boxed(b"jp2h", &header),
            boxed(b"jp2c", CODESTREAM),
        ]
        .concat()
    }

    /// **The opacity a JPEG 2000 file has is a mask beside it**, since whoever
    /// draws the image passes over the one inside (Table 89, `/SMaskInData`):
    /// the samples the file has for it. Colours multiplied by it already would
    /// be multiplied again, and are refused.
    #[test]
    fn a_jpeg_2000_file_s_opacity_is_a_mask_beside_it() {
        let file = first(&with_opacity(1)).expect("an image");
        let ImageData::Compressed(image) = file.image() else {
            panic!("a JPEG 2000 file goes in as it is");
        };
        assert_eq!(image.color_space, ImageColorSpace::DeviceRgb);
        let mask = image.soft_mask.expect("a mask");
        assert_eq!(
            (mask.width, mask.height, mask.bits_per_component),
            (1, 9, 8)
        );
        // The samples of the codestream itself, each through its palette entry.
        let grey = jpx_decode_request(CODESTREAM, &LIMITS, &JpxRequest::default(), &mut Vec::new());
        let (grey, _) = grey.expect("it decodes");
        let expected: Vec<u8> = grey.samples.iter().map(|s| s.wrapping_mul(3)).collect();
        let held = flate_decode(mask.data, &LIMITS, None);
        assert_eq!(held.expect("it inflates").data, expected);

        let reason = refused(&with_opacity(2));
        assert!(reason.contains("multiplied by its opacity"), "{reason}");
    }
}
