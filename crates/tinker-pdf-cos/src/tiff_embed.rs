//! A TIFF file becomes an image XObject.
//!
//! `png_embed.rs`'s counterpart, and the same module in shape: this is the one
//! that **chooses**, and the choice is the whole reason TIFF is worth reading
//! at all in a PDF engine.
//!
//! # Four of TIFF's codings already have a `/Filter` name
//!
//! A scanned page is the case that matters, and a scanned page is a G4 fax or
//! an LZW or DEFLATE strip. Every one of those is a PDF stream filter already:
//!
//! | `Compression` | `/Filter` | What is written |
//! | --- | --- | --- |
//! | 2, 3, 4 | `/CCITTFaxDecode` (7.4.6) | Table 11 from the directory's own `T4Options` and geometry |
//! | 5 | `/LZWDecode` (7.4.4) | nothing: §13's LZW **is** 7.4.4's, `/EarlyChange 1` included |
//! | 7, and 6 of a whole stream | `/DCTDecode` (7.4.8) | nothing; `JPEGTables` is spliced in front, which is still not a raster, and so is Adobe's marker where the components of 6's stream are RGB and nothing in it says so: the filter takes three for YCbCr, as `TiffScan::jpeg_transform` does in a strip of 7 |
//! | 8, 32946 | `/FlateDecode` (7.4.4) | `/Predictor 2` where the file used one, which Table 10 calls TIFF horizontal differencing |
//! | 34712 | `/JPXDecode` (7.4.9) | nothing in the dictionary: 7.4.9 has the filter read a whole JPX file and the strip is a codestream, so it is put into the smallest JP2 file there is, once its header is found to agree with the directory. A strip that is such a file already is placed |
//!
//! A CMYK file (`PhotometricInterpretation` 5, `InkSet` 1) takes the same
//! routes into `/DeviceCMYK`: §16's samples are ink amounts with zero as none,
//! which is what 8.6.4.4 means by a CMYK component, so nothing is converted —
//! unless a `DotRange` gives them a scale of their own, which the decoder undoes.
//! One of other inks (`InkSet` 2) is decoded, and its inks have to be told by
//! their names, since a TIFF says nothing else of what an ink looks like and a
//! PDF image of inks has to: the four of CMYK go into `/DeviceCMYK` by their
//! names, whatever order they come in, and with §16's red, green and blue inks
//! among them the image is `/DeviceRGB`, of the light that is left. An ink of
//! any other name is left out and the image is not complete; where there is no
//! other the file is refused.
//!
//! A YCbCr file (`PhotometricInterpretation` 6) is decoded into `/DeviceRGB`, but
//! for a JPEG strip whose colours are what `/DCTDecode` makes of it.
//!
//! A CIE `L*a*b*` file (`PhotometricInterpretation` 8, §23) is always
//! decoded — its `a*` and `b*` are two's complement and a PDF sample is not —
//! and the decoder's offset binary goes into [`ImageColorSpace::Lab`], a
//! `/Lab` array whose `/Range` makes every sample its own value exactly
//! (8.6.5.4, Table 90): a byte transform, and no conversion of colour.
//!
//! So the common case copies bytes, reads a directory and never builds a
//! raster — the same argument [`crate::png_embed`] makes for a PNG's IDAT, and
//! for the same reason: a comic archive or an XPS package is synthesised whole
//! at open, so whatever a page holds is held for the document's life.
//!
//! # What cannot pass through, and why each one cannot
//!
//! | TIFF feature | Why | Route |
//! | --- | --- | --- |
//! | More than one strip or tile | see below — this is the interesting one | join or recode a fax, decode the rest |
//! | `Compression` 1, none | there is nothing to pass *through*; the writer compresses the samples either way | decode |
//! | `Compression` 32773, PackBits | 7.4.5 reads the byte 128 as end-of-data where §9 reads it as a no-op, so a PackBits strip is not a `/RunLengthDecode` stream and a strip that happens to contain no 128 only looks like one | decode |
//! | LZW in the pre-1993 bit order | `/LZWDecode` is MSB-first with `/EarlyChange 1`; the other packing decodes to noise in every reader | decode (transcoded) |
//! | `PhotometricInterpretation` 0 outside the fax codings | it needs `/Decode [1 0]`, which [`CompressedImage`] does not carry | decode (inverted) |
//! | `PlanarConfiguration` 2 | PDF has no planar image; the samples have to be interleaved | decode |
//! | `FillOrder` 2 | PDF has no equivalent, and the bytes would have to be reversed to mean anything | recode a fax, decode the rest |
//! | `T4Options` bit 2 | it has each end-of-line end on a byte boundary, and `/EncodedByteAlign` has a reader go on to the boundary after a row, which there is inside the end-of-line | recode |
//! | `T4Options` bit 1, `T6Options` bit 1 | the uncompressed mode they allow is no code of 7.4.6's | recode where no row has it, else decode |
//! | A strip of `Compression` 7 that is arithmetic-coded, or of `Compression` 34712 that is a JPX file with more in it than one picture | neither filter has to read it | decode |
//! | A strip of `Compression` 7 whose frame is not of the directory's size | the page would have the frame's picture in the directory's shape | decode |
//! | 16-bit samples in an `II` file | 8.9.5.2's samples are big-endian; a little-endian file's are not | decode (swapped) |
//! | `SampleFormat` 2 or 3, or 32 bits | a signed or floating-point sample is a number, not an intensity, and Table 89 stops at 16 bits; `tiff.rs`'s `TiffSampleRange` maps it | decode |
//! | `ExtraSamples` | PDF wants a separate `/SMask` image, so the samples have to be split | decode, split, `/SMask` |
//! | A `DotRange`, or an RGB file's `ReferenceBlackWhite`, that is not all of the codes, and inks other than CMYK's | no component of a device space is on a scale of its own, and none is an ink but those four | decode |
//! | YCbCr under any coding but a JPEG's, or by other numbers than JFIF's | a filter undoes a coding, and only `/DCTDecode` converts, by JFIF's numbers | decode |
//! | Tiles | an edge tile is stored padded out to the tile size (p.67), so even one tile is not the raster its dictionary would declare | decode |
//! | Everything else | — | **pass through** |
//!
//! # The multi-strip caveat, decided per filter rather than waved at
//!
//! A PDF image is one stream. A TIFF is *n* strips. Concatenating them is only
//! legal where the concatenation is still one stream of that filter, which is
//! one filter of the four and one of the ways it is coded:
//!
//! - **`/CCITTFaxDecode`, one-dimensional or mixed** (`Compression` 2 and 3):
//!   a row coded by itself follows any other, so the strips follow each other
//!   ([`TiffRoute::Joined`]) — where nothing stands between their rows, such as
//!   the six end-of-lines that end a page (T.4 4.1.4) at the end of each.
//!   They are read each by itself and then as one, and joined where the rows
//!   are the same.
//! - **`/CCITTFaxDecode`, two-dimensional** (`Compression` 4): each strip is an
//!   independent T.6 stream whose first row is coded against an imaginary
//!   all-white reference line. Joined, strip 2's first row would be decoded
//!   against strip 1's last, which is a different picture rather than a damaged
//!   one. The rows are coded again as one stream ([`TiffRoute::Recoded`]), which
//!   loses nothing and stays the size of a fax, where a raster would not.
//! - **`/LZWDecode`**: each strip ends with code 257, EndOfInformation. A
//!   decoder stops there, so the second strip and everything after it is
//!   silently dropped.
//! - **`/FlateDecode`**: each strip is its own zlib stream with its own header
//!   and Adler-32. The second header would be read as compressed data.
//! - **`/DCTDecode`**: two JPEG datastreams end to end are not a JPEG.
//!
//! So [`TiffRoute::Placed`] means one strip and nothing else. A fax and a
//! scanned page are routinely one, because `RowsPerStrip` defaults to 2^32-1
//! (p.39) and a writer that does not set it has written exactly one.
//!
//! # What the pass-through gives up, said plainly
//!
//! A PNG carries a CRC-32 on every chunk, so `png_embed`'s pass-through can
//! check the bytes it is about to copy and [`crate::PngImageData::complete`]
//! means something. **A TIFF carries no checksum at all.** The most this
//! module can know without decompressing is that the strip the directory
//! pointed at is inside the file and is not empty, and that is exactly what
//! [`TiffImageData::complete`] reports on the placed route. A corrupt G4 strip
//! placed unchanged reaches the page as a corrupt G4 strip, and the renderer's
//! own fax recovery is what handles it — which is the same recovery it would
//! have applied had this module decoded first, so nothing is lost by not
//! looking.

use tinker_pdf_filters::{
    ccitt_decode, ccitt_g4_encode, jp2_file, jpx_header, tiff_scan_directory_within,
    tiff_scan_within, zlib_compress, CcittParams, CcittSource, ImageOrientation, JpegTransform,
    Limits, PictureShown, TiffCcitt, TiffColour, TiffCompression, TiffError, TiffImage, TiffLayout,
    TiffPhotometric, TiffPlanar, TiffResolution, TiffSampleFormat, TiffScan,
    Warning as FilterWarning,
};

use crate::build::{
    dct_decode_reads, jpeg_shape, jpeg_transform_flag, CompressedImage, DeviceSpace,
    ImageColorSpace, ImageData, ImageFilter, SoftMask, COMPONENTS_AS_THEY_ARE,
};

/// Which of the routes a TIFF took.
///
/// Public because it is the claim worth testing. "The pass-through happened"
/// and "the picture is right" are different assertions, and a build that
/// quietly decoded everything would satisfy the second while throwing away the
/// reason this module exists.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TiffRoute {
    /// The strip's own bytes reached the page, byte for byte, under the
    /// `/Filter` its `Compression` names.
    Placed,
    /// The strip's bytes and the file's `JPEGTables`, joined — TIFF Technical
    /// Note 2's two halves of one JPEG datastream — or Adobe's marker, which
    /// says to the filter what `PhotometricInterpretation` says to a TIFF's
    /// reader: that the components are RGB. Still no raster: the only work is a
    /// concatenation of subslices.
    Spliced,
    /// The strip's bytes, byte for byte, as the codestream of a JP2 file, which
    /// is what `/JPXDecode` reads.
    Wrapped,
    /// The bytes of a fax's strips, one after another, which are one fax.
    Joined,
    /// A fax's rows coded again as one, no sample of them decoded further than
    /// the one bit it is.
    Recoded,
    /// The file was decoded to samples and re-encoded.
    Decoded,
}

/// The `/ColorSpace` this module produces, holding its own palette.
enum OwnedSpace {
    Gray,
    Rgb,
    /// `/DeviceCMYK`, for `PhotometricInterpretation` 5.
    Cmyk,
    /// CIE `L*a*b*`, for `PhotometricInterpretation` 8: the decoder's offset
    /// binary, which [`ImageColorSpace::Lab`] reads exactly.
    Lab,
    /// `[/Indexed /DeviceRGB hival lookup]`. A TIFF `ColorMap` arrives from
    /// `tiff_scan` already transposed out of p.23's three arrays and scaled to
    /// eight bits, which is exactly the layout 8.6.6.3 wants.
    Indexed(Vec<u8>),
}

/// An `/SMask` sub-image, owned.
struct OwnedMask {
    width: u32,
    height: u32,
    bits_per_component: u8,
    filter: Option<ImageFilter>,
    data: Vec<u8>,
}

/// A TIFF prepared for [`crate::DocumentBuilder::add_image`].
///
/// It owns its buffers because every route but one produces them, and that one
/// — [`TiffRoute::Placed`] — copies one subslice rather than borrowing it so
/// that all have one lifetime. [`TiffImageData::image`] borrows
/// from this, so the value has to outlive the `add_image` call, which is also
/// what keeps the peak at one page's worth rather than the document's.
pub struct TiffImageData {
    width: u32,
    height: u32,
    bits_per_component: u8,
    space: OwnedSpace,
    filter: Option<ImageFilter>,
    data: Vec<u8>,
    soft_mask: Option<OwnedMask>,
    route: TiffRoute,
    complete: bool,
    warnings: Vec<FilterWarning>,
    orientation: Option<ImageOrientation>,
    resolution: Option<TiffResolution>,
}

impl TiffImageData {
    /// What to hand [`crate::DocumentBuilder::add_image`].
    #[must_use]
    pub fn image(&self) -> ImageData<'_> {
        ImageData::Compressed(CompressedImage {
            width: self.width,
            height: self.height,
            bits_per_component: self.bits_per_component,
            color_space: match &self.space {
                OwnedSpace::Gray => ImageColorSpace::DeviceGray,
                OwnedSpace::Rgb => ImageColorSpace::DeviceRgb,
                OwnedSpace::Cmyk => ImageColorSpace::DeviceCmyk,
                OwnedSpace::Lab => ImageColorSpace::Lab,
                OwnedSpace::Indexed(lookup) => ImageColorSpace::Indexed {
                    base: DeviceSpace::Rgb,
                    lookup,
                },
            },
            filter: self.filter,
            data: &self.data,
            // A TIFF has no `tRNS`: transparency is `ExtraSamples`, which is a
            // per-sample opacity and therefore an `/SMask` rather than
            // 8.9.6.4's range test. So this is always `None`, and it is not a
            // gap — there is nothing in the format a colour key would express.
            color_key_mask: None,
            soft_mask: self.soft_mask.as_ref().map(|m| SoftMask {
                width: m.width,
                height: m.height,
                bits_per_component: m.bits_per_component,
                filter: m.filter,
                data: &m.data,
            }),
        })
    }

    /// Width in pixels, from `ImageWidth`.
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// Height in pixels, from `ImageLength`.
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// Which route the file took.
    #[must_use]
    pub const fn route(&self) -> TiffRoute {
        self.route
    }

    /// Whether nothing was degraded.
    ///
    /// On the decoded route this is [`TiffImage::complete`] — a short strip, a
    /// damaged coded stream, a segment that would not decode — and a fax that
    /// is joined or coded again has been read whole. On the placed, spliced and
    /// wrapped routes it means the strip the directory pointed at is inside the
    /// file and is not empty, which is **the whole of what can be known without
    /// decompressing**: see the module note on the checksum a TIFF does not
    /// have.
    #[must_use]
    pub const fn complete(&self) -> bool {
        self.complete
    }

    /// What the directory says of how its picture is shown: its `Orientation`,
    /// for [`crate::DocumentBuilder::orient_image`], the samples of
    /// [`TiffImageData::image`] being in the order the file stores them in on
    /// every route, and its resolution.
    #[must_use]
    pub fn shown(&self) -> PictureShown {
        PictureShown {
            orientation: self.orientation,
            resolution: self.resolution.and_then(TiffResolution::stated),
        }
    }

    /// Dots per inch, from `XResolution`, `YResolution` and `ResolutionUnit`.
    ///
    /// `None` when the file states none, when it states `ResolutionUnit` 1 —
    /// p.38's "no absolute unit", which makes the numbers an aspect ratio and
    /// not a density — or when either is of nothing, or divided by nothing.
    ///
    /// A centimetre is 2.54 to the inch exactly, so the conversion is a
    /// multiplication and not an approximation. Nothing here defaults to 72 or
    /// to 96: what an absent resolution means is the caller's question, and
    /// XPS answers it with 13.4.1's 96 where a comic answers it by ignoring
    /// the tag entirely.
    #[must_use]
    pub fn dpi(&self) -> Option<(f64, f64)> {
        self.resolution?.stated()?.dpi()
    }

    /// `XResolution`, `YResolution` and `ResolutionUnit` as the directory holds
    /// them, for a format that reads them otherwise than TIFF 6.0 does: XPS
    /// takes a `ResolutionUnit` of 1 for inches (ECMA-388 9.1.5.3).
    #[must_use]
    pub fn resolution(&self) -> Option<TiffResolution> {
        self.resolution
    }

    /// Typed leniency records (ruling 10), from the directory walk and, on the
    /// decoded route, from the decode.
    #[must_use]
    pub fn warnings(&self) -> &[FilterWarning] {
        &self.warnings
    }
}

/// Reads a TIFF and prepares it for embedding, taking whichever route it needs.
///
/// `limits` bounds what is decoded; a strip that is placed, spliced or wrapped
/// builds no raster and so has nothing for a ceiling to stop.
///
/// # Errors
/// Any [`TiffError`]: a bad header, a `Compression` or
/// `PhotometricInterpretation` this build does not read, a geometry the
/// directory's own arrays cannot describe, and the rest of the refusals
/// [`tiff_scan_within`] already names.
pub fn tiff_image(bytes: &[u8], limits: &Limits) -> Result<TiffImageData, TiffError> {
    prepare(tiff_scan_within(bytes, limits)?, limits)
}

/// Directory `index` of the `NextIFD` chain, prepared exactly as
/// [`tiff_image`] prepares the first — for a caller that pages a multi-page
/// file, which is what a comic archive's scanned chapter is.
///
/// # Errors
/// [`TiffError::UnreadableDirectory`] for an index the chain does not reach,
/// and every refusal [`tiff_image`] names.
pub fn tiff_image_directory(
    bytes: &[u8],
    index: usize,
    limits: &Limits,
) -> Result<TiffImageData, TiffError> {
    prepare(tiff_scan_directory_within(bytes, index, limits)?, limits)
}

/// Which directories of a TIFF are pages, in the order of its `NextIFD` chain.
///
/// `NewSubfileType` (tag 254) says which are not: its bit 0 is a reduced copy of
/// another image of the file — the thumbnail many a scanner writes after the page
/// — and its bit 2 a transparency mask for one, as a directory whose
/// `PhotometricInterpretation` is 4 is whatever its subfile type says. The first
/// directory is a page whatever it is: it is the picture that a reader of one
/// image shows.
#[must_use]
pub fn tiff_pages(bytes: &[u8]) -> Vec<usize> {
    tiff_pages_within(bytes, &Limits::new(0))
}

/// [`tiff_pages`] of a file whose directories have the samples that `limits` let one
/// have.
#[must_use]
pub fn tiff_pages_within(bytes: &[u8], limits: &Limits) -> Vec<usize> {
    let scan = |index| tiff_scan_directory_within(bytes, index, limits);
    let directories = scan(0).map_or(1, |scan| scan.pages as usize);
    let is_a_page = |index: &usize| match scan(*index) {
        _ if *index == 0 => true,
        Ok(scan) => scan.subfile & 0b101 == 0,
        Err(error) => error != TiffError::UnsupportedPhotometric(4),
    };
    (0..directories.max(1)).filter(is_a_page).collect()
}

/// Whether directory `index` decodes to a whole picture, which the routes that
/// copy a strip do not find out. One past `limits` is not decoded, and nothing
/// says of it that it is damaged.
///
/// # Errors
/// Any [`TiffError`] of the decode.
pub(crate) fn tiff_reads_whole(
    bytes: &[u8],
    index: usize,
    limits: &Limits,
) -> Result<bool, TiffError> {
    match tiff_scan_directory_within(bytes, index, limits)?.decode(limits) {
        Ok(image) => Ok(image.complete),
        Err(TiffError::ExceedsOutputLimit { .. }) => Ok(true),
        Err(error) => Err(error),
    }
}

/// Both doors: choose a route for one scanned directory and take it.
fn prepare(scan: TiffScan<'_>, limits: &Limits) -> Result<TiffImageData, TiffError> {
    let mut image = if let Some(placed) = choose(&scan) {
        place(&scan, placed)
    } else if let Some(fax) = one_fax(&scan, limits) {
        fax
    } else {
        decode(&scan, limits)?
    };
    // Set here rather than in either constructor, because they are the two
    // fields that are the same on both routes: each is read off the directory
    // and never touched by whether the strip was placed or decoded.
    image.orientation = scan.orientation;
    image.resolution = scan.resolution;
    Ok(image)
}

/// What a placed strip needs beyond its own bytes.
struct Placed {
    filter: ImageFilter,
    bits_per_component: u8,
    space: PlacedSpace,
    /// The stream and its route, where it is more than the strip: the strip
    /// behind the tables of `Compression` 7, or in a JP2 file.
    around: Option<(Vec<u8>, TiffRoute)>,
}

enum PlacedSpace {
    Gray,
    Rgb,
    Cmyk,
    Indexed,
}

/// Whether a file can reach the page as its own bytes, and as what.
///
/// `None` sends it to the other routes. Every arm of this function is a row of
/// the module note's second table; nothing is refused here without a sentence
/// there saying why.
fn choose(scan: &TiffScan<'_>) -> Option<Placed> {
    // One stream in, one stream out. The module note works through what each of
    // the four filters makes of a concatenation.
    if scan.segments_needed() != 1 || scan.segments.first().copied().is_none_or(<[u8]>::is_empty) {
        return None;
    }
    // p.67: an edge tile is stored padded out to the full tile, so a
    // single-tile image whose dimensions are not the tile's carries rows and
    // columns the dictionary would not declare.
    if !matches!(scan.layout, TiffLayout::Strips { .. }) {
        return None;
    }
    if scan.planar != TiffPlanar::Chunky || scan.fill_order != 1 {
        return None;
    }
    // `ExtraSamples` is a per-sample opacity, which PDF wants as a separate
    // image; splitting it means having the samples.
    if usize::from(scan.samples_per_pixel) > scan.colour_channels() {
        return None;
    }
    // 8.9.5.2: a 16-bit sample is big-endian. A `II` file's is not.
    if scan.bits_per_sample == 16 && scan.little_endian {
        return None;
    }
    if !matches!(scan.bits_per_sample, 1 | 2 | 4 | 8 | 16) {
        return None;
    }
    // A signed or floating-point sample is a number that `tiff.rs` maps onto
    // an intensity; a placed strip would hand the renderer the bits unmapped.
    // It would do so with a code of ink or of light on a scale of its own.
    if scan.sample_format != TiffSampleFormat::Unsigned || !scan.has_whole_range() {
        return None;
    }

    let predictor = |colors: u32, flate: bool| -> Option<ImageFilter> {
        match scan.predictor {
            1 if flate => Some(ImageFilter::Flate),
            1 => Some(ImageFilter::Lzw),
            2 if flate => Some(ImageFilter::FlateTiffPredictor {
                colors,
                bits_per_component: u32::from(scan.bits_per_sample),
                columns: scan.width,
            }),
            2 => Some(ImageFilter::LzwTiffPredictor {
                colors,
                bits_per_component: u32::from(scan.bits_per_sample),
                columns: scan.width,
            }),
            _ => None,
        }
    };

    match scan.compression {
        TiffCompression::ModifiedHuffman | TiffCompression::CcittG3 | TiffCompression::CcittG4 => {
            if scan.bits_per_sample != 1 || scan.samples_per_pixel != 1 || scan.predictor != 1 {
                return None;
            }
            let fax = scan.ccitt?;
            if !table_11_says(scan, fax) {
                return None;
            }
            let photometric = match scan.photometric {
                TiffPhotometric::WhiteIsZero => false,
                TiffPhotometric::BlackIsZero => true,
                _ => return None,
            };
            Some(Placed {
                filter: ImageFilter::CcittFax(CcittParams {
                    k: fax.k,
                    columns: scan.width,
                    rows: scan.height,
                    // The one parameter that carries the photometric, and the
                    // reason no `/Decode` array is needed. `/BlackIs1 false`
                    // makes the filter emit 0 for a black run, and
                    // `/DeviceGray` renders 0 as black — which is what
                    // `WhiteIsZero` asked for, since its sample 1 is black.
                    // `BlackIsZero` reverses both halves and so reverses this.
                    black_is_1: photometric,
                    byte_align: fax.byte_align,
                    // A TIFF strip is not required to carry either, and
                    // `/Rows` above is the authority for where it ends.
                    end_of_line: false,
                    end_of_block: false,
                }),
                bits_per_component: 1,
                space: PlacedSpace::Gray,
                around: None,
            })
        }
        TiffCompression::Jpeg => {
            if scan.bits_per_sample != 8 || scan.predictor != 1 {
                return None;
            }
            let space = match (scan.photometric, scan.samples_per_pixel) {
                (TiffPhotometric::BlackIsZero, 1) => PlacedSpace::Gray,
                // 7.4.8 has `/DCTDecode` read three components as YCbCr and
                // convert them, which is what TIFF §21 asks the reader to do.
                (TiffPhotometric::Rgb | TiffPhotometric::YCbCr, 3) => PlacedSpace::Rgb,
                _ => return None,
            };
            // Technical Note 2: `SOI tables EOI` and `SOI frame EOI` join into
            // one datastream as the first without its EOI and the second
            // without its SOI.
            let strip = scan.segments.first().copied()?;
            let around = match scan.jpeg_tables {
                Some(tables)
                    if tables.len() > 4
                        && [tables, strip]
                            .iter()
                            .all(|part| part.starts_with(&[0xFF, 0xD8])) =>
                {
                    let whole = [tables.get(..tables.len() - 2)?, strip.get(2..)?].concat();
                    Some((whole, TiffRoute::Spliced))
                }
                _ => None,
            };
            let stream = around.as_ref().map_or(strip, |(whole, _)| whole);
            let shape = (scan.width, scan.height, scan.samples_per_pixel as u8);
            if dct_decode_reads(stream) == Some(false)
                || jpeg_shape(stream).is_some_and(|read| read != shape)
            {
                return None;
            }
            let transform = scan.jpeg_transform(stream);
            if transform == JpegTransform::Coded {
                return None;
            }
            // What is no luminance coding, with nothing in it that tells the
            // filter.
            let says_so = transform == JpegTransform::None && jpeg_transform_flag(stream).is_none();
            let around = match says_so {
                true => {
                    let (head, rest) = stream.split_at_checked(2)?;
                    let whole = [head, &COMPONENTS_AS_THEY_ARE, rest].concat();
                    Some((whole, TiffRoute::Spliced))
                }
                false => around,
            };
            Some(Placed {
                filter: ImageFilter::Dct,
                bits_per_component: 8,
                space,
                around,
            })
        }
        TiffCompression::Lzw | TiffCompression::Deflate => {
            let flate = scan.compression == TiffCompression::Deflate;
            if !flate && !scan.lzw_bit_order_is_standard() {
                return None;
            }
            let (space, colors) = match (scan.photometric, scan.samples_per_pixel) {
                (TiffPhotometric::BlackIsZero, 1) => (PlacedSpace::Gray, 1),
                (TiffPhotometric::Rgb, 3) => (PlacedSpace::Rgb, 3),
                (TiffPhotometric::Separated, 4) if scan.inks.is_none() => (PlacedSpace::Cmyk, 4),
                // 8.6.6.3 caps `/hival` at 255, so an indexed image is at most
                // eight bits whatever TIFF would allow.
                (TiffPhotometric::Palette, 1) if scan.bits_per_sample <= 8 => {
                    (PlacedSpace::Indexed, 1)
                }
                _ => return None,
            };
            Some(Placed {
                filter: predictor(colors, flate)?,
                bits_per_component: scan.bits_per_sample as u8,
                space,
                around: None,
            })
        }
        TiffCompression::Jpeg2000 => {
            // The header is read first and has to agree with the directory — the
            // size, and one or three colour channels over 8 or 16 bits with no
            // opacity — because a `/JPXDecode` image is drawn from its
            // codestream and a disagreement would draw something the
            // directory did not describe. Anything else is decoded, and so is a
            // codestream that no JP2 file can say the colour of.
            if scan.predictor != 1 {
                return None;
            }
            let strip = scan.segments.first().copied()?;
            let header = jpx_header(strip, &Limits::new(usize::MAX)).ok()?;
            let space = match (scan.photometric, scan.samples_per_pixel, header.components) {
                (TiffPhotometric::BlackIsZero, 1, 1) => PlacedSpace::Gray,
                (TiffPhotometric::Rgb, 3, 3) => PlacedSpace::Rgb,
                _ => return None,
            };
            if header.width != scan.width
                || header.height != scan.height
                || header.opacity
                || !header.plain
                || u16::from(header.precision) != scan.bits_per_sample
            {
                return None;
            }
            Some(Placed {
                filter: ImageFilter::Jpx,
                bits_per_component: header.precision,
                space,
                around: match strip {
                    [0xFF, 0x4F, ..] => Some((jp2_file(strip)?, TiffRoute::Wrapped)),
                    _ => None,
                },
            })
        }
        // Nothing to pass through, and the module note's second table says why
        // for each.
        TiffCompression::None | TiffCompression::PackBits => None,
    }
}

/// The default route: the strip reaches the page as the bytes the file holds.
fn place(scan: &TiffScan<'_>, placed: Placed) -> TiffImageData {
    let strip = scan.segments.first().copied().unwrap_or(&[]);
    let (data, route) = placed
        .around
        .unwrap_or_else(|| (strip.to_vec(), TiffRoute::Placed));

    TiffImageData {
        width: scan.width,
        height: scan.height,
        bits_per_component: placed.bits_per_component,
        space: match placed.space {
            PlacedSpace::Gray => OwnedSpace::Gray,
            PlacedSpace::Rgb => OwnedSpace::Rgb,
            PlacedSpace::Cmyk => OwnedSpace::Cmyk,
            PlacedSpace::Indexed => OwnedSpace::Indexed(scan.color_map.clone()),
        },
        filter: Some(placed.filter),
        data,
        soft_mask: None,
        route,
        orientation: None,
        resolution: None,
        // Everything a directory walk can know. See the module note: there is
        // no checksum in a TIFF to compare, so this is a claim about the file's
        // structure and not about its bytes.
        complete: !strip.is_empty()
            && !scan
                .warnings
                .iter()
                .any(|w| matches!(w, FilterWarning::TiffDirectoryCycle)),
        warnings: scan.warnings.clone(),
    }
}

/// Whether 7.4.6's Table 11 can say how a fax is coded: it has nothing for
/// end-of-lines that end on a byte boundary (`T4Options` bit 2), nor for the
/// uncompressed mode that bit 1 of `T4Options` or of `T6Options` allows.
fn table_11_says(scan: &TiffScan<'_>, fax: TiffCcitt) -> bool {
    !fax.uncompressed && !(fax.byte_align && scan.compression == TiffCompression::CcittG3)
}

/// A fax in more strips than one, or with the bits of its bytes the other way
/// about, as one stream of a bit a sample: the strips' own bytes where they are
/// one fax as they follow each other, and otherwise their rows coded anew.
///
/// `None` for what is no fax, and for one with a strip that does not read whole
/// or whose rows are past `limits`: [`decode`] makes what there is of the first
/// and refuses the second.
fn one_fax(scan: &TiffScan<'_>, limits: &Limits) -> Option<TiffImageData> {
    let fax = scan.ccitt?;
    let TiffLayout::Strips { rows_per_strip } = scan.layout else {
        return None;
    };
    let black_is_1 = match scan.photometric {
        TiffPhotometric::WhiteIsZero => false,
        TiffPhotometric::BlackIsZero => true,
        _ => return None,
    };
    if scan.bits_per_sample != 1 || scan.samples_per_pixel != 1 || scan.predictor != 1 {
        return None;
    }
    let stride = usize::try_from(scan.width.div_ceil(8)).ok()?;
    let size = |rows: u32| stride.checked_mul(usize::try_from(rows).ok()?);
    let held = size(scan.height).filter(|held| *held <= limits.max_output)?;
    let params = |rows: u32| CcittParams {
        k: fax.k,
        columns: scan.width,
        rows,
        black_is_1,
        byte_align: fax.byte_align,
        end_of_line: fax.byte_align && scan.compression == TiffCompression::CcittG3,
        end_of_block: false,
    };

    let needed = usize::try_from(scan.segments_needed()).ok()?;
    let mut rows = Vec::with_capacity(held);
    let mut joined = Vec::new();
    let mut left = scan.height;
    for strip in scan.segments.iter().take(needed) {
        let turned: Vec<u8>;
        let strip = if scan.fill_order == 2 {
            turned = strip.iter().map(|byte| byte.reverse_bits()).collect();
            &turned
        } else {
            *strip
        };
        let high = rows_per_strip.min(left);
        let (read, warnings) = ccitt_decode(strip, &params(high), held);
        // An end-of-line that the first row lacks is no row that is missing.
        let whole = |warning: &FilterWarning| *warning == FilterWarning::MissingEndOfLine;
        if !warnings.iter().all(whole) || Some(read.len()) != size(high) {
            return None;
        }
        rows.extend_from_slice(&read);
        joined.extend_from_slice(strip);
        left -= high;
    }
    if left != 0 || rows.is_empty() {
        return None;
    }

    // A row coded two-dimensionally (`k` negative) is coded against the one
    // before it, which for the first of a strip is none.
    let one = params(scan.height);
    let joins = scan.fill_order == 1
        && fax.k >= 0
        && table_11_says(scan, fax)
        && ccitt_decode(&joined, &one, held) == (rows.clone(), Vec::new());
    let (data, params, route) = if joins {
        (joined, one, TiffRoute::Joined)
    } else {
        let source = CcittSource {
            columns: scan.width,
            rows: scan.height,
            black_is_1,
            stride,
            end_of_block: true,
            data: &rows,
        };
        let anew = CcittParams {
            k: -1,
            byte_align: false,
            end_of_line: false,
            end_of_block: true,
            ..one
        };
        (ccitt_g4_encode(&source).ok()?, anew, TiffRoute::Recoded)
    };
    Some(TiffImageData {
        width: scan.width,
        height: scan.height,
        bits_per_component: 1,
        space: OwnedSpace::Gray,
        filter: Some(ImageFilter::CcittFax(params)),
        data,
        soft_mask: None,
        route,
        orientation: None,
        resolution: None,
        complete: true,
        warnings: scan.warnings.clone(),
    })
}

/// The fallback: build the raster, split the alpha off, re-deflate both.
///
/// Re-deflating is lossless — DEFLATE is — so [`ImageData::Jpeg`]'s
/// generational-loss argument does not transfer to this path. It happens here
/// rather than in the writer so the buffer this value holds for the document's
/// life is the compressed one.
fn decode(scan: &TiffScan<'_>, limits: &Limits) -> Result<TiffImageData, TiffError> {
    let lights = scan.inks.as_deref().map(|inks| {
        let lights = inks.iter().map(|ink| light_of(ink));
        lights.collect::<Vec<Option<[bool; 3]>>>()
    });
    if lights
        .as_ref()
        .is_some_and(|of| of.iter().all(Option::is_none))
    {
        return Err(TiffError::UnsupportedInkSet(2));
    }
    let image = scan.decode(limits)?;
    let (mut space, mut samples, alpha) = split(&image);
    if let Some(lights) = &lights {
        (space, samples) = of_inks(lights, &samples, usize::from(image.bits_per_component / 8));
    }
    let all_known = lights.is_none_or(|of| of.iter().all(Option::is_some));

    Ok(TiffImageData {
        width: image.width,
        height: image.height,
        bits_per_component: image.bits_per_component,
        space,
        filter: Some(ImageFilter::Flate),
        data: zlib_compress(&samples),
        soft_mask: alpha.map(|a| OwnedMask {
            width: image.width,
            height: image.height,
            bits_per_component: image.bits_per_component,
            filter: Some(ImageFilter::Flate),
            data: zlib_compress(&a),
        }),
        route: TiffRoute::Decoded,
        orientation: None,
        resolution: None,
        complete: image.complete && all_known,
        warnings: image.warnings,
    })
}

/// Which of red, green and blue an ink lets through, by its name: the four inks
/// of CMYK, and the three that §16 has beside them in "an image made up of a
/// cyan, magenta, yellow, red, green, blue, and black inks".
fn light_of(ink: &str) -> Option<[bool; 3]> {
    Some(match ink.to_ascii_lowercase().as_str() {
        "cyan" => [false, true, true],
        "magenta" => [true, false, true],
        "yellow" => [true, true, false],
        "black" => [false, false, false],
        "red" => [true, false, false],
        "green" => [false, true, false],
        "blue" => [false, false, true],
        _ => return None,
    })
}

/// The amounts of so many inks, `unit` bytes each, as the samples of a space
/// that a PDF image has. `lights` is [`light_of`] each, `None` for an ink that is
/// left out.
///
/// CMYK's inks are `/DeviceCMYK`'s components as they stand, with none of one
/// that is not there. With others among them the image is of the light that is
/// left: each ink takes its amount of what the ones before it let through, which
/// is what 8.6.4.4's relation is for those four, `(1 - c)(1 - k)` of the red.
fn of_inks(lights: &[Option<[bool; 3]>], samples: &[u8], unit: usize) -> (OwnedSpace, Vec<u8>) {
    let process = [
        [false, true, true],
        [true, false, true],
        [true, true, false],
        [false, false, false],
    ];
    // Where each of CMYK's four is among the samples of a pixel.
    let at = process.map(|own| lights.iter().position(|light| *light == Some(own)));
    let known = lights.iter().flatten().count();
    let of_cmyk = at.iter().flatten().count() == known;
    let pixels = samples.chunks_exact((lights.len() * unit).max(1));
    if of_cmyk {
        let mut out = Vec::with_capacity(samples.len() / lights.len() * 4);
        for pixel in pixels {
            for ink in at {
                let own = ink.and_then(|ink| pixel.get(ink * unit..(ink + 1) * unit));
                out.extend_from_slice(own.unwrap_or(&[0; 2][..unit]));
            }
        }
        return (OwnedSpace::Cmyk, out);
    }
    let most = if unit == 2 { 65_535.0 } else { 255.0 };
    let mut out = Vec::with_capacity(samples.len() / lights.len() * 3);
    for pixel in pixels {
        let mut left = [1.0f64; 3];
        for (amount, light) in pixel.chunks_exact(unit).zip(lights) {
            let Some(light) = light else {
                continue;
            };
            let amount = amount
                .iter()
                .fold(0u32, |held, &b| held << 8 | u32::from(b));
            for (left, passes) in left.iter_mut().zip(light) {
                if !passes {
                    *left *= 1.0 - f64::from(amount) / most;
                }
            }
        }
        for left in left {
            let level = (left * most + 0.5).floor() as u16;
            match unit {
                2 => out.extend_from_slice(&level.to_be_bytes()),
                _ => out.push(level as u8),
            }
        }
    }
    (OwnedSpace::Rgb, out)
}

/// Separates an interleaved alpha channel from the colour it came with.
///
/// `png_embed`'s `split` over the same four layouts, which is why
/// [`TiffColour`] has exactly [`tinker_pdf_filters::PngColour`]'s four: two
/// decoders feed one `/SMask` split, and a second layout to learn would be a
/// second place to get it wrong.
fn split(image: &TiffImage) -> (OwnedSpace, Vec<u8>, Option<Vec<u8>>) {
    // 8 or 16 bits, so one or two bytes a component.
    let unit = usize::from(image.bits_per_component / 8).max(1);
    let (colour_components, has_alpha) = match image.colour {
        TiffColour::Grey => (1usize, false),
        TiffColour::GreyAlpha => (1, true),
        TiffColour::Rgb => (3, false),
        TiffColour::Rgba => (3, true),
        TiffColour::Cmyk => (4, false),
        TiffColour::CmykAlpha => (4, true),
        TiffColour::Lab => (3, false),
        TiffColour::LabAlpha => (3, true),
        // Whose space [`of_inks`] finds.
        TiffColour::Inks(inks) => (usize::from(inks), false),
        TiffColour::InksAlpha(inks) => (usize::from(inks), true),
    };
    let space = match (image.colour, colour_components) {
        (TiffColour::Lab | TiffColour::LabAlpha, _) => OwnedSpace::Lab,
        (_, 1) => OwnedSpace::Gray,
        (_, 4) => OwnedSpace::Cmyk,
        _ => OwnedSpace::Rgb,
    };

    if !has_alpha {
        return (space, image.data.clone(), None);
    }

    let colour_bytes = colour_components * unit;
    let stride = colour_bytes + unit;
    let pixels = image.data.len() / stride;
    let mut colour = Vec::with_capacity(pixels * colour_bytes);
    let mut alpha = Vec::with_capacity(pixels * unit);
    for pixel in image.data.chunks_exact(stride) {
        colour.extend_from_slice(&pixel[..colour_bytes]);
        alpha.extend_from_slice(&pixel[colour_bytes..]);
    }
    (space, colour, Some(alpha))
}

#[cfg(test)]
mod tests;
