//! Image recompression and downsampling on save: [`crate::write::SaveOptions::images`].
//!
//! Off by default, and off means **off**: with [`ImagePolicy::Keep`] the pass
//! is never entered and every image stream is written through as the
//! file stored it, byte for byte. A caller who asks names a coding per image
//! kind and, optionally, a resolution, and gets back a report naming every
//! image by object reference — what it carries now, or why it was left as it
//! was (ruling 10).
//!
//! A save that undoes the filters of its streams ([`WriteOptions::undo_filters`])
//! has the image codecs undone here ([`undo`]), whatever the policy, because the
//! writer reads no image: each image as its samples, wherever a stream of them
//! says what the codec said.
//!
//! # Why the switch is on `SaveOptions` and not `WriteOptions::images`
//!
//! The row this closes asked for a `WriteOptions::images`. It is on the
//! facade's save door for the reason font subsetting is, and one more.
//!
//! - **The resolution needs the interpreter.** "No more than N pixels per
//!   inch" is a property of where an image is *drawn*, not of the image: the
//!   same object placed as a thumbnail and as a full page has two resolutions.
//!   Placements come from interpreting every content stream that draws it —
//!   pages, form XObjects at any depth, annotation appearances, and what each
//!   of them draws through: a tiling pattern's cell, a Type 3 glyph's
//!   procedure, a soft mask's group — and the interpreter is
//!   `tinker-pdf-content`, which `tinker-pdf-cos` does not depend on
//!   (`cargo xtask dag`). A `WriteOptions::images` carrying a resolution would
//!   be a field the crate holding it cannot act on, the silent-flag shape
//!   `write.rs`'s module header rejects for fonts.
//! - **`WriteOptions` describes bytes on disk**, and its writer reads no
//!   image: what it does with filters it does with every stream's alike, and an
//!   image codec it leaves as it is. This pass runs *before* that writer, on
//!   the editor.
//!
//! # What is recoded, and how
//!
//! Every image XObject the document holds — swept from the cross-reference
//! table of [`tinker_pdf_cos::DocumentEditor::view`], so an image this editor
//! added is found too — is read through [`crate::Document::image_samples`]'s
//! reader, which is the functions the renderer decodes by, so an image stored
//! as a JPEG, a JPEG 2000 image, a fax or a JBIG2 page is coded again from the
//! samples a page draws, in the image's own colour space. It is one of two
//! kinds:
//!
//! - **Bilevel**: one component at one bit (an `/ImageMask`, a one-bit
//!   `DeviceGray`, a one-bit `/Indexed`, a fax, a JBIG2 page), coded as
//!   [`BilevelCodec`] says: deflate, ITU-T T.6 (`/CCITTFaxDecode` with
//!   `/K -1`), or T.88 (`/JBIG2Decode`) as one generic region or as the shapes
//!   the image repeats and where they stand. Each is lossless, so the samples
//!   come back bit for bit, and none is ever downsampled — a mean of black and
//!   white is grey, which a one-bit image cannot hold.
//! - **Continuous**: everything else, coded as [`ContinuousCodec`] says:
//!   deflate, lossless at any depth, or JPEG (T.81) with **the caller's
//!   quantisation tables**, their own or a [`JpegPreset`]'s, which needs eight
//!   bits and one or three components. There is no quality number, for the
//!   reason `tinker_pdf_filters::jpeg_encode`'s header gives at length. Which
//!   process a JPEG is written by, and on which Huffman tables, change what it
//!   weighs and no sample of it ([`ImageRecoding::jpeg_process`],
//!   [`ImageRecoding::jpeg_huffman`]).
//!
//! An image that is another image's `/SMask` or `/Mask` is coverage rather
//! than a picture, and is coded losslessly whatever the continuous codec: a
//! quantiser's ringing on an edge of alpha is a halo around the edge.
//!
//! **Downsampling** ([`ImageRecoding::max_ppi`]) leaves **no placement of the
//! image finer than the caller's number on either axis**: a placement whose
//! transform maps the unit square's `x` axis to a vector `L` units of default
//! user space long — `√(a² + b²)`, measured as `Page::images` measures a
//! placement's resolution (`images::placement_axes`) — on a page whose
//! `/UserUnit` is `u` shows `Width` samples over `L · u / 72` inches
//! (7.7.3.3), a resolution on the paper whatever the page's unit. An image
//! finer than that is brought down by the filter the caller names
//! ([`Resampling`], `crate::resample`): by the box filter unless they do, one
//! whole factor per axis, `ceil(finest ppi / max_ppi)`, each sample the mean of
//! its block; or by the average or the bicubic, to the most samples that size
//! holds at that resolution. One no finer than [`ImageRecoding::threshold_ppi`]
//! on either axis is left as it is. An image drawn at several sizes is measured
//! where it is drawn finest, for that to be true of every one of them, and the
//! larger ones have less than the number; measured where it is drawn largest
//! ([`MeasuredAt::Largest`]) it leaves that one with the number, and none with
//! less. Only an eight-bit, non-indexed image is resampled. One that is masked
//! by coverage is averaged by what shows of it: each sample weighs by the
//! opacity its mask gives it, so that what the mask hides stays hidden.
//!
//! **The result is kept only if it is smaller** than the stream the file
//! stored, as the font pass keeps a face whose subset came out no smaller. An
//! image coded as symbols is two streams, and the second counts with all its
//! object costs the file.
//!
//! **An image there is nothing to do with is not decoded to find it so.** Its
//! dictionary, and the header of a codec that states its own frame, say its
//! kind, its size and its depth, which is all the policy asks.
//!
//! What a codec said of its samples and a stream does not, the dictionary says
//! instead: the frame's own `/Width`, `/Height` and `/BitsPerComponent`, a
//! `/ColorSpace` where a JPEG or a JPEG 2000 image names none and is in the
//! device space of its own components, and an `/SMask` for the opacity a
//! JPEG 2000 image is masked by under `/SMaskInData 1`
//! ([`Recoded::soft_mask`]). The keys that said something of the codec alone
//! go with it, `/Decode` on a JPEG 2000 image among them, which a page passes
//! over there (8.9.5.4) and would apply to a stream.
//!
//! # What is left whole, by name
//!
//! Every image the pass does not rewrite is in [`ImageReport::untouched`]
//! with an [`UntouchedImageReason`], and an image rewritten without the
//! downsampling asked for says why in [`Recoded::resolution_kept`]:
//!
//! - **No samples to code**: a filter that gives none here (`Crypt`, a name
//!   this build does not know, a codec another filter follows), a codec's own
//!   refusal, or a stencil mask stored through a codec read for colour.
//! - **Samples in another file** (7.3.8.2), which are not here to code. A save
//!   that is asked to take them in ([`crate::write::SaveOptions::external`])
//!   does it before this pass reads anything, and the image is then one like
//!   any other; what it could not take in is left whole.
//! - **Samples that are partly this reader's**: an image codec that gave every
//!   sample and named the damage it stepped over to do it. The picture the
//!   file still holds is left for a reader that makes more of it, and not
//!   written down as whole.
//! - **What only the codec says**: a JPEG 2000 image whose own opacity its
//!   colours are multiplied by, or that stands beside an `/SMask`; one in a
//!   colour its file specifies and no device space is; one of no `/ColorSpace`
//!   in a document that defines a default for the device space it is in
//!   (8.6.5.6), which remaps a space an image names and not one it leaves out;
//!   a JPEG of more than eight bits, and a JPEG 2000 image of sixteen in
//!   DeviceGray or DeviceRGB, whose bytes on a page are not the ones a stream's
//!   would be;
//!   and a JPEG 2000 image under a colour-key `/Mask`, whose ranges are of the
//!   depth its codestream was coded in, which its samples are scaled from.
//! - **A colour-key `/Mask`** (8.9.6.4) under a lossy coding or a resample:
//!   which pixels are masked is decided by exact sample equality, and neither
//!   preserves it. A lossless coding does, and is allowed.
//! - **A soft mask with `/Matte`** (11.6.5.3), and its parent, are never
//!   resampled: the matte relation requires the mask and the image to keep
//!   the same dimensions, and the two need not share placements.
//! - **`/Indexed`**: samples are palette indices, which neither a quantiser
//!   nor a mean means anything for.
//! - **Depth or components** a coding cannot carry.
//! - **No placement**: an image no page and no appearance draws — one nothing
//!   names, or a pattern nothing is painted with — is recoded but never
//!   resampled, because there is no resolution to measure.
//!
//! **A `/Decode` array is preserved by every operation this pass performs**,
//! so no image is left whole for one: a lossless coding keeps the samples it
//! applies to, and 8.9.5.2's map is affine per component, so a block mean
//! of samples is the block mean of what they decode to and a quantiser's error
//! is scaled by `(Dmax - Dmin) / 255`, never amplified. The row anticipated a
//! `/Decode` that could not be kept; none of the codings here produces one.
//!
//! Inline images (8.9.7) are part of a content stream and are not touched.

use std::borrow::Cow;
use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex};

use tinker_pdf_content::{
    interpret, Device, FontSource, Form, Glyph, GraphicsState, ImageRef, MaskGroup, Matrix,
    PathSegment, StateParameters, Token, Tokenizer, Type3Glyph,
};
use tinker_pdf_cos::appearance::streams_of;
use tinker_pdf_cos::{
    ArchivalProfile, ArchivalRefusal, CosDocument, Dict, DocumentEditor, Name, ObjRef, Object,
    Rect, Resolve, StreamData, WriteMode, WriteOptions, XrefEntry,
};
use tinker_pdf_filters::DeflateLevel;
pub use tinker_pdf_filters::{JpegHuffman, JpegPreset, JpegProcess};

use crate::images::{sample_at, ImageOpacity, ImageSpace, SampleCodec};
use crate::kept::KeptStreamReason;
use crate::resample::{self, Filter, Raster};
use crate::resources::{matrix_at, CellWalk, Operation, PageResources};
use crate::samples::{ImageSamples, SampleRefusal};
use crate::Parallelism;

/// What a save does to the document's images. See [`crate::write::SaveOptions::images`].
///
/// A scanned document made small enough to be sent, and what became of its pictures:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, ImageData, JpegPreset};
/// use tinker_pdf::write::{save, SaveOptions};
/// use tinker_pdf::{BilevelCodec, ContinuousCodec, ImagePolicy, ImageRecoding, JpegTables};
///
/// # let noise: Vec<u8> =
/// #     (0u32..64 * 64).map(|n| (n.wrapping_mul(2_654_435_761) >> 24) as u8).collect();
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_image(b"Im", &ImageData::Gray8 { width: 64, height: 64, data: &noise });
/// # builder.add_page(200.0, 100.0, |page| page.image(b"Im", 20.0, 20.0, 60.0, 60.0));
/// # let document = Document::open(builder.finish())?;
/// let jpeg = ContinuousCodec::Jpeg(JpegTables::preset(JpegPreset::AnnexK));
/// let mut options = SaveOptions::default();
/// assert_eq!(options.images, ImagePolicy::Keep, "a save leaves them as they are");
/// options.images = ImagePolicy::Recode(ImageRecoding::new(jpeg, BilevelCodec::CcittG4));
/// let saved = save(&mut document.editor(), &options);
/// let report = saved.images.report().ok_or("no picture was looked at")?;
/// assert!(report.bytes_after() < report.bytes_before());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
pub enum ImagePolicy {
    /// Write every image stream through exactly as the file stored it. **The
    /// default**: a save that was not asked to change pictures does not.
    #[default]
    Keep,
    /// Recode, and optionally downsample, as the recoding says.
    Recode(ImageRecoding),
}

/// How each kind of image is coded, and at what resolution. See this module's
/// documentation.
///
/// Pictures for a screen: at most 96 pixels to an inch where they are largest, the sharp way,
/// and those left alone that would hardly get smaller:
///
/// ```
/// # use tinker_pdf::write::{save, SaveOptions};
/// # use tinker_pdf::{Document, DocumentBuilder, ImageData, JpegPreset, JpegTables};
/// use tinker_pdf::{BilevelCodec, ContinuousCodec, ImagePolicy, ImageRecoding};
/// use tinker_pdf::{MeasuredAt, Resampling};
///
/// # let noise: Vec<u8> =
/// #     (0u32..64 * 64).map(|n| (n.wrapping_mul(2_654_435_761) >> 24) as u8).collect();
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_image(b"Im", &ImageData::Gray8 { width: 64, height: 64, data: &noise });
/// # builder.add_page(200.0, 100.0, |page| page.image(b"Im", 20.0, 20.0, 24.0, 24.0));
/// # let document = Document::open(builder.finish())?;
/// # let jpeg = ContinuousCodec::Jpeg(JpegTables::preset(JpegPreset::AnnexK));
/// let recoding = ImageRecoding::new(jpeg, BilevelCodec::Keep)
///     .with_max_ppi(96.0)
///     .with_measured_at(MeasuredAt::Largest)
///     .with_threshold_ppi(120.0)
///     .with_resampling(Resampling::Bicubic);
/// let options = SaveOptions { images: ImagePolicy::Recode(recoding), ..SaveOptions::default() };
/// let saved = save(&mut document.editor(), &options);
/// let report = saved.images.report().ok_or("no picture was looked at")?;
/// // Drawn at a third of an inch, it had 192 of them to an inch.
/// assert_eq!((report.recoded[0].size, report.recoded[0].resized), ((64, 64), (32, 32)));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ImageRecoding {
    /// Images of more than one bit, or more than one component.
    pub continuous: ContinuousCodec,
    /// The process a [`ContinuousCodec::Jpeg`] is written by, baseline unless
    /// named: its samples are the same under both.
    pub jpeg_process: JpegProcess,
    /// The Huffman tables it is coded with, Annex K's unless named: its
    /// samples are the same on both.
    pub jpeg_huffman: JpegHuffman,
    /// One-bit, one-component images, `/ImageMask` included.
    pub bilevel: BilevelCodec,
    /// The finest resolution, in pixels per inch on either axis, any
    /// placement of a continuous image is left at; `None` resamples nothing.
    /// A value that is not a finite positive number resamples nothing either.
    pub max_ppi: Option<f64>,
    /// How an image is brought to that resolution, by [`Resampling::Box`]
    /// unless named.
    pub resampling: Resampling,
    /// What resolution, in pixels per inch, a continuous image has to be finer
    /// than on one axis or the other, where it is placed finest, to be
    /// resampled at all; `None` asks no more than [`ImageRecoding::max_ppi`]
    /// does. One above that leaves alone the images a resample would soften
    /// and hardly shrink.
    pub threshold_ppi: Option<f64>,
    /// Which of its placements both resolutions are read at, for an image that
    /// is drawn at several sizes: the finest of them, unless named.
    pub measured_at: MeasuredAt,
}

/// Which of the sizes an image is drawn at says how fine it is. An axis is
/// measured by itself, so that two placements may each say it of one.
///
/// A picture that is a small one on the cover and fills a page inside, kept fine enough for
/// the page:
///
/// ```
/// # use tinker_pdf::write::{save, SaveOptions};
/// # use tinker_pdf::{BilevelCodec, ContinuousCodec, ImagePolicy, ImageRecoding};
/// # use tinker_pdf::{Document, DocumentBuilder, ImageData, JpegPreset, JpegTables};
/// use tinker_pdf::MeasuredAt;
///
/// # let noise: Vec<u8> =
/// #     (0u32..64 * 64).map(|n| (n.wrapping_mul(2_654_435_761) >> 24) as u8).collect();
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_image(b"Im", &ImageData::Gray8 { width: 64, height: 64, data: &noise });
/// # builder.add_page(200.0, 100.0, |page| page.image(b"Im", 20.0, 20.0, 16.0, 16.0));
/// # builder.add_page(200.0, 100.0, |page| page.image(b"Im", 20.0, 20.0, 32.0, 32.0));
/// # let document = Document::open(builder.finish())?;
/// # let jpeg = ContinuousCodec::Jpeg(JpegTables::preset(JpegPreset::AnnexK));
/// let width_at = |measured: MeasuredAt| {
///     let recoding = ImageRecoding::new(jpeg, BilevelCodec::Keep).with_max_ppi(72.0);
///     let images = ImagePolicy::Recode(recoding.with_measured_at(measured));
///     let options = SaveOptions { images, ..SaveOptions::default() };
///     let saved = save(&mut document.editor(), &options);
///     saved.images.report().map(|report| report.recoded[0].resized.0)
/// };
/// assert_eq!(width_at(MeasuredAt::Largest), Some(32));
/// assert_eq!(width_at(MeasuredAt::Smallest), Some(16), "for the cover alone");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum MeasuredAt {
    /// The smallest, where its samples lie finest: no placement is left finer
    /// than [`ImageRecoding::max_ppi`], and a larger one is left coarser by as
    /// much as it is larger.
    #[default]
    Smallest,
    /// The largest: none is left with less than [`ImageRecoding::max_ppi`]
    /// that had it, and a smaller one is left finer.
    Largest,
}

impl MeasuredAt {
    /// The one of two lengths an axis is measured by.
    fn of(self, one: f64, other: f64) -> f64 {
        match self {
            MeasuredAt::Smallest => one.min(other),
            MeasuredAt::Largest => one.max(other),
        }
    }
}

/// How an image is brought to the resolution [`ImageRecoding::max_ppi`] asks
/// for. Each new sample is a weighted mean of the old ones about it, a
/// component at a time, computed in integers and rounded once.
///
/// How near each way comes to the resolution that is asked for:
///
/// ```
/// # use tinker_pdf::write::{save, SaveOptions};
/// # use tinker_pdf::{BilevelCodec, ContinuousCodec, ImagePolicy, ImageRecoding};
/// # use tinker_pdf::{Document, DocumentBuilder, ImageData, JpegPreset, JpegTables};
/// use tinker_pdf::Resampling;
///
/// # let noise: Vec<u8> =
/// #     (0u32..60 * 60).map(|n| (n.wrapping_mul(2_654_435_761) >> 24) as u8).collect();
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_image(b"Im", &ImageData::Gray8 { width: 60, height: 60, data: &noise });
/// # builder.add_page(200.0, 100.0, |page| page.image(b"Im", 20.0, 20.0, 36.0, 36.0));
/// # let document = Document::open(builder.finish())?;
/// # let jpeg = ContinuousCodec::Jpeg(JpegTables::preset(JpegPreset::AnnexK));
/// let width_by = |resampling: Resampling| {
///     let recoding = ImageRecoding::new(jpeg, BilevelCodec::Keep).with_max_ppi(90.0);
///     let images = ImagePolicy::Recode(recoding.with_resampling(resampling));
///     let options = SaveOptions { images, ..SaveOptions::default() };
///     let saved = save(&mut document.editor(), &options);
///     saved.images.report().map(|report| report.recoded[0].resized.0)
/// };
/// // It is drawn half an inch wide: 90 to an inch are 45 of them.
/// assert_eq!(width_by(Resampling::Average), Some(45));
/// assert_eq!(width_by(Resampling::Box), Some(30), "each the mean of four whole samples");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Resampling {
    /// The mean of a block of whole samples, the same block at every sample:
    /// the least whole factor on each axis that is no finer than asked, which
    /// can leave an image at little more than half of that.
    #[default]
    Box,
    /// The mean of the area a new sample covers, the old samples at its edges
    /// weighing by the part of them inside: the resolution asked for, to the
    /// whole sample below it.
    Average,
    /// The same size, the old samples weighed by Keys' cubic convolution
    /// kernel (`a` = −1/2) as wide as the new samples are: sharper than a
    /// mean, and an edge comes out with a little overshoot, held to what a
    /// sample can be.
    Bicubic,
}

impl ImageRecoding {
    /// Codes each kind as given, at its own resolution.
    #[must_use]
    pub fn new(continuous: ContinuousCodec, bilevel: BilevelCodec) -> ImageRecoding {
        ImageRecoding {
            continuous,
            jpeg_process: JpegProcess::default(),
            jpeg_huffman: JpegHuffman::default(),
            bilevel,
            max_ppi: None,
            resampling: Resampling::default(),
            threshold_ppi: None,
            measured_at: MeasuredAt::default(),
        }
    }

    /// The same, a JPEG written by `process`.
    #[must_use]
    pub fn with_jpeg_process(mut self, process: JpegProcess) -> ImageRecoding {
        self.jpeg_process = process;
        self
    }

    /// The same, a JPEG coded with `huffman`'s tables.
    ///
    /// The same picture in fewer bytes, for a program that has the time to count its codes first:
    ///
    /// ```
    /// # use tinker_pdf::write::{save, SaveOptions};
    /// # use tinker_pdf::{BilevelCodec, ContinuousCodec, ImagePolicy, ImageRecoding};
    /// # use tinker_pdf::{Document, DocumentBuilder, ImageData, JpegPreset, JpegTables};
    /// use tinker_pdf::{JpegHuffman, JpegProcess};
    ///
    /// # let noise: Vec<u8> =
    /// #     (0u32..64 * 64).map(|n| (n.wrapping_mul(2_654_435_761) >> 24) as u8).collect();
    /// # let mut builder = DocumentBuilder::new();
    /// # builder.add_image(b"Im", &ImageData::Gray8 { width: 64, height: 64, data: &noise });
    /// # builder.add_page(200.0, 100.0, |page| page.image(b"Im", 20.0, 20.0, 60.0, 60.0));
    /// # let document = Document::open(builder.finish())?;
    /// # let jpeg = ContinuousCodec::Jpeg(JpegTables::preset(JpegPreset::AnnexK));
    /// let bytes = |recoding: ImageRecoding| {
    ///     let images = ImagePolicy::Recode(recoding);
    ///     let options = SaveOptions { images, ..SaveOptions::default() };
    ///     let saved = save(&mut document.editor(), &options);
    ///     saved.images.report().map(|report| report.recoded[0].after)
    /// };
    /// let plain = ImageRecoding::new(jpeg, BilevelCodec::Keep);
    /// let counted = plain.clone().with_jpeg_huffman(JpegHuffman::Optimised);
    /// assert!(bytes(counted.clone()) < bytes(plain));
    /// // As a page in a browser shows it: roughly first, and then all of it.
    /// assert!(bytes(counted.with_jpeg_process(JpegProcess::Progressive)).is_some());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    #[must_use]
    pub fn with_jpeg_huffman(mut self, huffman: JpegHuffman) -> ImageRecoding {
        self.jpeg_huffman = huffman;
        self
    }

    /// The same, with no placement finer than `ppi` on either axis.
    #[must_use]
    pub fn with_max_ppi(mut self, ppi: f64) -> ImageRecoding {
        self.max_ppi = Some(ppi);
        self
    }

    /// The same, an image brought to that resolution by `resampling`.
    #[must_use]
    pub fn with_resampling(mut self, resampling: Resampling) -> ImageRecoding {
        self.resampling = resampling;
        self
    }

    /// The same, an image left at its own where no placement is finer than
    /// `ppi`.
    #[must_use]
    pub fn with_threshold_ppi(mut self, ppi: f64) -> ImageRecoding {
        self.threshold_ppi = Some(ppi);
        self
    }

    /// Reads the resolution of an image drawn at several sizes at the one
    /// named.
    #[must_use]
    pub fn with_measured_at(mut self, at: MeasuredAt) -> ImageRecoding {
        self.measured_at = at;
        self
    }
}

/// How a continuous-tone image is coded.
///
/// Photographs for whoever wants no bit of them changed, and for whoever wants them small:
///
/// ```
/// use tinker_pdf::{ContinuousCodec, JpegPreset, JpegTables};
///
/// let codec = |is_archive: bool| match is_archive {
///     true => ContinuousCodec::Flate,
///     false => ContinuousCodec::Jpeg(JpegTables::preset(JpegPreset::AnnexK)),
/// };
/// assert_eq!(codec(true), ContinuousCodec::Flate);
/// assert!(matches!(codec(false), ContinuousCodec::Jpeg(tables) if !tables.subsampled));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ContinuousCodec {
    /// As stored, unless it is resampled — then deflated, losslessly, at its
    /// new size.
    Keep,
    /// `/FlateDecode`, lossless.
    Flate,
    /// JPEG (`/DCTDecode`) with these tables.
    Jpeg(JpegTables),
}

/// The caller's quantisation tables for [`ContinuousCodec::Jpeg`]: their own, or
/// a preset's ([`JpegTables::preset`]).
///
/// Natural row-major order, **not** zig-zag (the encoder applies B.2.4.1's
/// zig-zag in the DQT segment); every element must be 1 to 255. A grey image
/// uses `luminance` alone.
///
/// Tables of a program's own, the preset's with the colours kept as well as the light is, and
/// a quarter as many of them:
///
/// ```
/// use tinker_pdf::{ContinuousCodec, JpegPreset, JpegTables};
///
/// let preset = JpegTables::preset(JpegPreset::AnnexKHalved);
/// let tables = JpegTables { chrominance: preset.luminance, subsampled: true, ..preset };
/// assert_eq!(tables.luminance, tables.chrominance);
/// assert_ne!(ContinuousCodec::Jpeg(tables), ContinuousCodec::Jpeg(preset));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JpegTables {
    /// The table for `Y`, or for the one component of a grey image.
    pub luminance: [u8; 64],
    /// The table for `Cb` and `Cr`.
    pub chrominance: [u8; 64],
    /// 4:2:0 chrominance (each chrominance sample covers two by two pixels)
    /// rather than 4:4:4. Off is the one whose error the tables alone bound.
    pub subsampled: bool,
}

impl JpegTables {
    /// The tables `preset` names, at 4:4:4.
    #[must_use]
    pub fn preset(preset: JpegPreset) -> JpegTables {
        let (luminance, chrominance) = preset.tables();
        JpegTables {
            luminance,
            chrominance,
            subsampled: false,
        }
    }
}

/// How a bilevel image is coded. Every coding is lossless.
///
/// The smallest that a page of text in one ink can be, for a document that is kept for long:
///
/// ```
/// # use tinker_pdf::write::{save, SaveOptions};
/// # use tinker_pdf::{Document, DocumentBuilder, ImageData};
/// use tinker_pdf::{BilevelCodec, ContinuousCodec, ImagePolicy, ImageRecoding};
///
/// # let mut rows = vec![0xFFu8; 64 * 8];
/// # for row in rows.chunks_mut(8).filter(|row| row.len() == 8).step_by(3) {
/// #     row[2..6].fill(0x5A);
/// # }
/// # let mut builder = DocumentBuilder::new();
/// # let page = tinker_pdf::CompressedImage {
/// #     width: 64,
/// #     height: 64,
/// #     bits_per_component: 1,
/// #     color_space: tinker_pdf::ImageColorSpace::DeviceGray,
/// #     filter: None,
/// #     data: &rows,
/// #     color_key_mask: None,
/// #     soft_mask: None,
/// # };
/// # builder.add_image(b"Im", &ImageData::Compressed(page));
/// # builder.add_page(200.0, 100.0, |page| page.image(b"Im", 20.0, 20.0, 60.0, 60.0));
/// # let document = Document::open(builder.finish())?;
/// let bytes = |bilevel: BilevelCodec| {
///     let recoding = ImageRecoding::new(ContinuousCodec::Keep, bilevel);
///     let images = ImagePolicy::Recode(recoding);
///     let saved = save(&mut document.editor(), &SaveOptions { images, ..SaveOptions::default() });
///     saved.images.report().map(|report| report.bytes_after()).unwrap_or(usize::MAX)
/// };
/// let ways = [BilevelCodec::CcittG4, BilevelCodec::Jbig2Generic, BilevelCodec::Jbig2Symbols];
/// let smallest = ways.into_iter().min_by_key(|&way| bytes(way)).ok_or("there is no way")?;
/// assert!(bytes(smallest) < bytes(BilevelCodec::Keep));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum BilevelCodec {
    /// As stored.
    Keep,
    /// `/FlateDecode`.
    Flate,
    /// ITU-T T.6, `/CCITTFaxDecode` with `/K -1`.
    CcittG4,
    /// An ITU-T T.88 generic region, `/JBIG2Decode`.
    Jbig2Generic,
    /// `/JBIG2Decode` by ITU-T T.88's symbols: each shape the image repeats
    /// coded once, in a stream of its own ([`Recoded::globals`]), where it
    /// stands each time, and a generic region of the rest. Two shapes are one
    /// symbol where every pixel of them is the same, so nothing is
    /// substituted. An image this makes no smaller is coded as
    /// [`BilevelCodec::Jbig2Generic`] codes it, and reported as that.
    Jbig2Symbols,
}

/// The coding an image carries after the pass.
///
/// What a list of a document's pictures says each of them is now:
///
/// ```
/// # use tinker_pdf::write::{save, SaveOptions};
/// # use tinker_pdf::{BilevelCodec, ContinuousCodec, ImagePolicy, ImageRecoding, JpegPreset};
/// # use tinker_pdf::{Document, DocumentBuilder, ImageData, JpegTables};
/// use tinker_pdf::ImageCoding;
///
/// # let noise: Vec<u8> =
/// #     (0u32..4096).map(|n| (n.wrapping_mul(2_654_435_761) >> 24) as u8).collect();
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_image(b"Im", &ImageData::Gray8 { width: 64, height: 64, data: &noise });
/// # builder.add_page(200.0, 100.0, |page| page.image(b"Im", 20.0, 20.0, 60.0, 60.0));
/// # let document = Document::open(builder.finish())?;
/// # let jpeg = ContinuousCodec::Jpeg(JpegTables::preset(JpegPreset::AnnexK));
/// # let images = ImagePolicy::Recode(ImageRecoding::new(jpeg, BilevelCodec::Keep));
/// # let saved = save(&mut document.editor(), &SaveOptions { images, ..SaveOptions::default() });
/// let told = |coding: ImageCoding| match coding {
///     ImageCoding::Jpeg => "nearly as it was",
///     _ => "just as it was", // Every other coding gives back what it was given.
/// };
/// let report = saved.images.report().ok_or("no picture was looked at")?;
/// assert_eq!(told(report.recoded[0].coding), "nearly as it was");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ImageCoding {
    /// `/FlateDecode`.
    Flate,
    /// `/DCTDecode`.
    Jpeg,
    /// `/CCITTFaxDecode`, G4.
    CcittG4,
    /// `/JBIG2Decode`, one generic region.
    Jbig2Generic,
    /// `/JBIG2Decode`, the symbols of [`Recoded::globals`] where they stand,
    /// and a generic region of the rest.
    Jbig2Symbols,
}

/// Why an image was left as the file stored it, or kept its resolution.
///
/// Whether a picture that was left as it was is at fault, or as small as it can be:
///
/// ```
/// # use tinker_pdf::write::{save, SaveOptions};
/// # use tinker_pdf::{BilevelCodec, ContinuousCodec, ImagePolicy, ImageRecoding, JpegPreset};
/// # use tinker_pdf::{Document, DocumentBuilder, ImageData, JpegTables};
/// use tinker_pdf::UntouchedImageReason;
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_image(b"Im", &ImageData::Gray8 { width: 2, height: 1, data: &[0, 255] });
/// # builder.add_page(200.0, 100.0, |page| page.image(b"Im", 20.0, 20.0, 60.0, 60.0));
/// # let document = Document::open(builder.finish())?;
/// # let jpeg = ContinuousCodec::Jpeg(JpegTables::preset(JpegPreset::AnnexK));
/// # let images = ImagePolicy::Recode(ImageRecoding::new(jpeg, BilevelCodec::Keep));
/// # let saved = save(&mut document.editor(), &SaveOptions { images, ..SaveOptions::default() });
/// let told = |reason: &UntouchedImageReason| match reason {
///     UntouchedImageReason::Damaged { .. } => "Get a whole copy of the file.".to_string(),
///     UntouchedImageReason::NotSmaller => "It is as small as it gets.".to_string(),
///     other => format!("It stays: {other}."),
/// };
/// let report = saved.images.report().ok_or("no picture was looked at")?;
/// assert_eq!(told(&report.untouched[0].reason), "It is as small as it gets.");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum UntouchedImageReason {
    /// The policy asks nothing of this kind of image.
    ///
    /// Remedy: ask for this kind of image in the policy (`ImagePolicy`), where
    /// it is to change.
    NotAsked,
    /// Its bytes are in another file (7.3.8.2), and
    /// [`crate::write::SaveOptions::external`] did not take them in.
    ///
    /// Remedy: have the save take the data in with `SaveOptions::external`.
    External,
    /// Stored through a filter that gives no samples: `Crypt`, a name this
    /// build does not know, an image codec another filter follows, or one past
    /// the most that are read of a stream's.
    ///
    /// Remedy: have the program that made the document write the image with one
    /// filter that is read.
    Filter {
        /// The filter's name, as the file writes it, or the first 127 bytes of
        /// a longer one.
        name: String,
    },
    /// The filters failed, or produced fewer bytes than the image's size, its
    /// components and its depth promise — or the dictionary states no positive
    /// 32-bit `/Width`, `/Height` or a depth 8.9.5.1 allows, or for a fax or a
    /// JBIG2 page a side past the 65 536 those are read to. No other size is
    /// refused for being large: what it costs is samples, and those are
    /// bounded where every stream is decoded.
    ///
    /// Remedy: get a whole copy of the file, or have the image written again.
    Undecodable,
    /// The image codec's own decoder refused the stream.
    ///
    /// Remedy: get a whole copy of the file, or have the image written again.
    Codec {
        /// Which.
        codec: SampleCodec,
        /// Its reason.
        why: String,
    },
    /// The image codec's decoder gave every sample and tolerated damage to do
    /// it, so that some of them are its own way past it and not the picture.
    ///
    /// Remedy: get a whole copy of the file. The image stays as it is, damage
    /// and all.
    Damaged {
        /// What it tolerated, by the names [`crate::PageImage::warnings`]
        /// gives them.
        warnings: Vec<String>,
    },
    /// A `/ColorSpace` whose component count this pass cannot read.
    ///
    /// Remedy: have the program that made the document write the image's colour
    /// space again.
    UnknownColourSpace,
    /// The `/ColorSpace` has another number of components than the image
    /// codec's samples.
    ///
    /// Remedy: have the program that made the document write the image's colour
    /// space again.
    SpaceMismatch {
        /// The space's.
        space: u8,
        /// The samples'.
        samples: u8,
    },
    /// An image codec's image that names no `/ColorSpace`, in a document that
    /// defines a default colour space (8.6.5.6) for the device space its
    /// samples are in: a stream has to name that space, and the default would
    /// take the name's place.
    ///
    /// Remedy: have the program that made the document name the image's colour
    /// space.
    UnstatedSpace,
    /// A JPEG 2000 image that names no `/ColorSpace` and whose own colour
    /// specification (7.4.9) is one no device space is.
    ///
    /// Remedy: none is needed: the image stays as it is.
    CodestreamColour,
    /// A stencil mask (8.9.6.2) stored as a JPEG or as a JPEG 2000 image, the
    /// codecs read for colour.
    ///
    /// Remedy: none is needed: the image stays as it is.
    Stencil,
    /// A JPEG 2000 image the page masks by its own opacity (Table 89's
    /// `/SMaskInData`) where no soft mask says the same: its colours are
    /// multiplied by that opacity, it names an `/SMask` as well, or it is
    /// itself another image's mask.
    ///
    /// Remedy: none is needed: the image stays as it is.
    Opacity,
    /// A colour-key `/Mask` (8.9.6.4): a lossy coding or a resample would
    /// change which samples it masks, and any coding of a JPEG 2000 image the
    /// depth it is of, which is the one the codestream was coded in.
    ///
    /// Remedy: none is needed: the image stays as it is, since its mask would
    /// be another. A soft mask in its place would let it change.
    ColourKeyMask,
    /// A soft mask carrying `/Matte`, or the image it masks (11.6.5.3): the
    /// two must keep the same dimensions.
    ///
    /// Remedy: none is needed: the image stays as it is, with the size that its
    /// soft mask has.
    Matte,
    /// `/Indexed`: palette indices, which no quantiser or mean applies to.
    ///
    /// Remedy: none is needed: the image stays as it is. Deflate suits it
    /// better than a lossy coding.
    Indexed,
    /// A depth the coding or the resample cannot carry, or no stream says as
    /// its codec did: a JPEG of more than eight bits, and a JPEG 2000 image of
    /// sixteen in DeviceGray or DeviceRGB.
    ///
    /// Remedy: none is needed: the image stays as it is, with every bit that it
    /// has.
    Depth {
        /// Bits a sample has: `/BitsPerComponent`, or the codec's own.
        bits: u8,
    },
    /// A component count the JPEG coding cannot carry (it codes one or three).
    ///
    /// Remedy: none is needed: the image stays as it is. Deflate takes any
    /// number of colours.
    Components {
        /// How many.
        count: u8,
    },
    /// One bit: a mean of black and white is grey.
    ///
    /// Remedy: none is needed: the image stays as it is. A coding for black and
    /// white suits it better.
    Bilevel,
    /// No page and no annotation's normal appearance draws it, itself or
    /// through a form, a pattern, a glyph or a soft mask, so there is no
    /// resolution to measure.
    ///
    /// Remedy: none is needed: no page shows the image, and it stays as it is.
    /// Take it out of the resources that name it, where nobody wants it.
    Unplaced,
    /// The new coding was no smaller than the stored one.
    ///
    /// Remedy: none is needed: the image is as small as it gets by this coding.
    NotSmaller,
    /// The encoder refused, in its own words.
    ///
    /// Remedy: none is needed: the image stays as it is.
    Encoder(String),
}

impl core::fmt::Display for UntouchedImageReason {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            UntouchedImageReason::NotAsked => f.write_str("the policy asks nothing of it"),
            UntouchedImageReason::External => f.write_str("its samples are in another file"),
            UntouchedImageReason::Filter { name } => {
                write!(f, "stored through /{name}, which gives no samples here")
            }
            UntouchedImageReason::Undecodable => f.write_str("its samples would not decode"),
            UntouchedImageReason::Codec { codec, why } => {
                write!(f, "the {codec:?} decoder refused: {why}")
            }
            UntouchedImageReason::Damaged { warnings } => {
                write!(f, "it is damaged: {}", warnings.join(", "))
            }
            UntouchedImageReason::UnknownColourSpace => {
                f.write_str("its colour space's components cannot be counted")
            }
            UntouchedImageReason::SpaceMismatch { space, samples } => write!(
                f,
                "its colour space has {space} components and its samples {samples}"
            ),
            UntouchedImageReason::UnstatedSpace => f.write_str(
                "it names no colour space, and the document defines a default for the one \
                 a stream would name (8.6.5.6)",
            ),
            UntouchedImageReason::CodestreamColour => {
                f.write_str("its codestream's own colour is no device space")
            }
            UntouchedImageReason::Stencil => {
                f.write_str("a stencil mask stored through a codec read for colour")
            }
            UntouchedImageReason::Opacity => {
                f.write_str("no soft mask says what its own opacity does (/SMaskInData)")
            }
            UntouchedImageReason::ColourKeyMask => {
                f.write_str("a colour-key /Mask decides by exact sample (8.9.6.4)")
            }
            UntouchedImageReason::Matte => {
                f.write_str("a /Matte soft mask keeps its image's size (11.6.5.3)")
            }
            UntouchedImageReason::Indexed => f.write_str("its samples are palette indices"),
            UntouchedImageReason::Depth { bits } => write!(f, "{bits} bits per component"),
            UntouchedImageReason::Components { count } => {
                write!(f, "{count} components, and a JPEG codes one or three")
            }
            UntouchedImageReason::Bilevel => f.write_str("one bit: resampling makes grey"),
            UntouchedImageReason::Unplaced => f.write_str("no page and no appearance draws it"),
            UntouchedImageReason::NotSmaller => f.write_str("the new coding was no smaller"),
            UntouchedImageReason::Encoder(why) => write!(f, "the encoder refused: {why}"),
        }
    }
}

/// An image the reader has no samples of is left as stored, for its reason.
impl From<SampleRefusal> for UntouchedImageReason {
    fn from(refusal: SampleRefusal) -> UntouchedImageReason {
        match refusal {
            SampleRefusal::NotAnImage | SampleRefusal::Geometry | SampleRefusal::Samples => {
                UntouchedImageReason::Undecodable
            }
            SampleRefusal::External => UntouchedImageReason::External,
            SampleRefusal::Filter { name } => UntouchedImageReason::Filter { name },
            SampleRefusal::Codec { codec, why } => UntouchedImageReason::Codec { codec, why },
            SampleRefusal::ColorSpace => UntouchedImageReason::UnknownColourSpace,
            SampleRefusal::Components { space, samples } => {
                UntouchedImageReason::SpaceMismatch { space, samples }
            }
            SampleRefusal::Stencil => UntouchedImageReason::Stencil,
            SampleRefusal::CodestreamColour => UntouchedImageReason::CodestreamColour,
        }
    }
}

/// One image the pass rewrote.
///
/// How much each picture of a document gave, the one that gave most first:
///
/// ```
/// # use tinker_pdf::write::{save, SaveOptions};
/// # use tinker_pdf::{BilevelCodec, ContinuousCodec, ImagePolicy, ImageRecoding, JpegPreset};
/// # use tinker_pdf::{Document, DocumentBuilder, ImageData, JpegTables};
/// use tinker_pdf::Recoded;
///
/// # let noise: Vec<u8> =
/// #     (0u32..64 * 64).map(|n| (n.wrapping_mul(2_654_435_761) >> 24) as u8).collect();
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_image(b"A", &ImageData::Gray8 { width: 32, height: 32, data: &noise[..1024] });
/// # builder.add_image(b"B", &ImageData::Gray8 { width: 64, height: 64, data: &noise });
/// # builder.add_page(200.0, 100.0, |page| {
/// #     page.image(b"A", 20.0, 20.0, 60.0, 60.0);
/// #     page.image(b"B", 90.0, 20.0, 60.0, 60.0);
/// # });
/// # let document = Document::open(builder.finish())?;
/// # let jpeg = ContinuousCodec::Jpeg(JpegTables::preset(JpegPreset::AnnexK));
/// # let images = ImagePolicy::Recode(ImageRecoding::new(jpeg, BilevelCodec::Keep));
/// # let saved = save(&mut document.editor(), &SaveOptions { images, ..SaveOptions::default() });
/// # let report = saved.images.report().ok_or("no picture was looked at")?;
/// let mut recoded: Vec<Recoded> = report.recoded.clone();
/// recoded.sort_by_key(|one| one.after as isize - one.before as isize);
/// assert_eq!(recoded.iter().map(|one| one.size.0).collect::<Vec<_>>(), [64, 32]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Recoded {
    /// The image XObject.
    pub image: ObjRef,
    /// What it is coded as now.
    pub coding: ImageCoding,
    /// Samples across and down before: `/Width` and `/Height`, or the own
    /// size of a JPEG's or a JPEG 2000 image's frame.
    pub size: (u32, u32),
    /// `/Width` and `/Height` after, which differ when it was resampled.
    pub resized: (u32, u32),
    /// The stream's stored bytes before.
    pub before: usize,
    /// And after, those of [`Recoded::soft_mask`] and [`Recoded::globals`]
    /// among them.
    pub after: usize,
    /// Downsampling was asked for and not done to this image, and why.
    pub resolution_kept: Option<UntouchedImageReason>,
    /// The `/SMask` image written for the opacity a JPEG 2000 image carried
    /// within its own codestream and was masked by (Table 89's
    /// `/SMaskInData 1`), deflated.
    pub soft_mask: Option<ObjRef>,
    /// The stream written for the symbols of an image coded as
    /// [`ImageCoding::Jbig2Symbols`], which its `/DecodeParms` names under
    /// `/JBIG2Globals` (7.4.7).
    pub globals: Option<ObjRef>,
}

/// One image written through as the file stored it.
///
/// A line for each picture that a save left as it was:
///
/// ```
/// # use tinker_pdf::write::{save, SaveOptions};
/// # use tinker_pdf::{BilevelCodec, ContinuousCodec, ImagePolicy, ImageRecoding};
/// # use tinker_pdf::{Document, DocumentBuilder, ImageData};
/// use tinker_pdf::{UntouchedImage, UntouchedImageReason};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_image(b"Im", &ImageData::Gray8 { width: 2, height: 1, data: &[0, 255] });
/// # builder.add_page(200.0, 100.0, |page| page.image(b"Im", 20.0, 20.0, 60.0, 60.0));
/// # let document = Document::open(builder.finish())?;
/// # let recoding = ImageRecoding::new(ContinuousCodec::Keep, BilevelCodec::CcittG4);
/// # let images = ImagePolicy::Recode(recoding);
/// # let saved = save(&mut document.editor(), &SaveOptions { images, ..SaveOptions::default() });
/// # let report = saved.images.report().ok_or("no picture was looked at")?;
/// let left: &UntouchedImage = report.untouched.first().ok_or("none was left")?;
/// assert_eq!(left.reason, UntouchedImageReason::NotAsked);
/// assert!(left.to_string().ends_with("the policy asks nothing of it"));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct UntouchedImage {
    /// The image XObject.
    pub image: ObjRef,
    /// Its stored bytes.
    pub bytes: usize,
    /// Why.
    pub reason: UntouchedImageReason,
}

impl core::fmt::Display for UntouchedImage {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "image {} {} R left as stored ({} bytes): {}",
            self.image.num, self.image.gen, self.bytes, self.reason
        )
    }
}

/// What an image pass did, every image in object order.
///
/// What to say of a document that was made smaller, or could not be:
///
/// ```
/// # use tinker_pdf::write::{save, SaveOptions};
/// # use tinker_pdf::{BilevelCodec, ContinuousCodec, ImagePolicy, ImageRecoding, JpegPreset};
/// # use tinker_pdf::{Document, DocumentBuilder, ImageData, JpegTables};
/// use tinker_pdf::ImageReport;
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_image(b"Im", &ImageData::Gray8 { width: 2, height: 1, data: &[0, 255] });
/// # builder.add_page(200.0, 100.0, |page| page.image(b"Im", 20.0, 20.0, 60.0, 60.0));
/// # let document = Document::open(builder.finish())?;
/// # let jpeg = ContinuousCodec::Jpeg(JpegTables::preset(JpegPreset::AnnexK));
/// # let images = ImagePolicy::Recode(ImageRecoding::new(jpeg, BilevelCodec::Keep));
/// # let saved = save(&mut document.editor(), &SaveOptions { images, ..SaveOptions::default() });
/// let report: &ImageReport = saved.images.report().ok_or("no picture was looked at")?;
/// let told = match report.bytes_before() - report.bytes_after() {
///     0 => format!("{} pictures, as small as they get.", report.untouched.len()),
///     saved => format!("{} pictures gave {saved} bytes.", report.recoded.len()),
/// };
/// assert_eq!(told, "1 pictures, as small as they get.");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImageReport {
    /// Every image rewritten.
    pub recoded: Vec<Recoded>,
    /// Every image written through as stored, and why (ruling 10).
    pub untouched: Vec<UntouchedImage>,
}

impl ImageReport {
    /// The image streams' stored bytes before the pass.
    #[must_use]
    pub fn bytes_before(&self) -> usize {
        self.recoded.iter().map(|r| r.before).sum::<usize>()
            + self.untouched.iter().map(|u| u.bytes).sum::<usize>()
    }

    /// And after.
    #[must_use]
    pub fn bytes_after(&self) -> usize {
        self.recoded.iter().map(|r| r.after).sum::<usize>()
            + self.untouched.iter().map(|u| u.bytes).sum::<usize>()
    }
}

/// Runs the pass over every image the editor's document holds.
///
/// `work` is the save door's tally, when it is counting: the walk that finds
/// each image's placements counts into it, and so does every stream the pass
/// decodes — the pages' and appearances' content, each form, cell, procedure
/// and mask's group they draw through, and the samples of each image it
/// recodes. `parallelism` is the threads a JPEG 2000 image is decoded on.
pub(crate) fn apply(
    editor: &mut DocumentEditor,
    recoding: &ImageRecoding,
    effort: DeflateLevel,
    work: Option<&Arc<crate::stats::Work>>,
    parallelism: Parallelism,
) -> ImageReport {
    let source = Source::of(editor, work, parallelism);
    let max_ppi = recoding.max_ppi.filter(|ppi| ppi.is_finite() && *ppi > 0.0);
    let placements = if max_ppi.is_some() {
        walk(&source.view, recoding.measured_at, work)
    } else {
        BTreeMap::new()
    };

    let images = sweep(editor, &source.view);
    let masks = mask_targets(editor, &images);
    let pass = Pass {
        recoding,
        effort,
        max_ppi,
        source,
    };
    let mut report = ImageReport::default();
    for image in &images {
        let mut placed = placements.get(&image.reference.num).copied();
        // A mask is drawn wherever an image it masks is drawn.
        for parent in masks
            .parents
            .get(&image.reference.num)
            .into_iter()
            .flatten()
        {
            if let Some(theirs) = placements.get(parent) {
                let at = recoding.measured_at;
                placed = Some(placed.map_or(*theirs, |ours| ours.with(theirs, at)));
            }
        }
        let job = Job {
            placed,
            ..Job::of(image, &masks)
        };
        let outcome = if pass.source.has(editor, image.reference) {
            recode_one(editor, &pass, &job)
        } else {
            Err(UntouchedImageReason::Undecodable)
        };
        match outcome {
            Ok(recoded) => report.recoded.push(recoded),
            Err(reason) => report.untouched.push(UntouchedImage {
                image: image.reference,
                bytes: stored_len(&pass.source.view, image.reference),
                reason,
            }),
        }
    }
    report
}

/// Writes the samples of every image that an image codec coded in place of
/// what it coded them as, for a save that undoes the filters of its streams
/// and compresses nothing ([`WriteOptions::undo_filters`]): the writer undoes
/// the others, and has no reader of images. An update, which writes what the
/// editor changed, has only that undone.
///
/// What that adds to the file is no more than `room` bytes. An image stays in
/// its codec where there is no room for its samples, and where no stream says
/// of them what a page reads in the codec's ([`held_by_its_codec`],
/// [`own_opacity`]).
pub(crate) fn undo(
    editor: &mut DocumentEditor,
    options: &WriteOptions,
    room: usize,
    work: Option<&Arc<crate::stats::Work>>,
    parallelism: Parallelism,
) -> UndoneImages {
    let source = Source::of(editor, work, parallelism);
    let images = sweep(editor, &source.view);
    let masks = mask_targets(editor, &images);
    let is_rewrite = options.mode == WriteMode::Rewrite;
    let mut done = UndoneImages::default();
    for image in &images {
        let is_written = is_rewrite || editor.has_changed(image.reference);
        if is_written && source.has(editor, image.reference) {
            let job = Job::of(image, &masks);
            let left = room - done.added;
            let reason = match undo_one(editor, &source, &job, left, &Coded::plain) {
                Ok(added) => {
                    done.added += added;
                    continue;
                }
                Err(Stays::Uncoded) => continue,
                Err(Stays::NoRoom) => KeptStreamReason::NoRoom,
                Err(Stays::Untouched(reason)) => KeptStreamReason::Image(reason),
            };
            done.kept.insert(image.reference.num, reason);
        }
    }
    done
}

/// Writes the samples, deflated with `effort`, of every JPEG 2000 image that a document under
/// `profile` does not have as its file, as the builder does. One stays that is deeper than the
/// part has, for in fewer bits its samples would be others, and one whose samples no stream says
/// of what a page reads in the codec's ([`held_by_its_codec`], [`own_opacity`]): each is there to
/// be refused.
pub(crate) fn as_archived(
    editor: &mut DocumentEditor,
    profile: &ArchivalProfile,
    effort: DeflateLevel,
    work: Option<&Arc<crate::stats::Work>>,
    parallelism: Parallelism,
) {
    let source = Source::of(editor, work, parallelism);
    let every = sweep(editor, &source.view);
    let is_as_samples = |image: &&Found| {
        let filter = image.dict.get(Name::FILTER);
        let filter = resolve(editor, filter.unwrap_or(&Object::Null));
        let last = match &filter {
            Object::Array(chain) => chain.last().map(|last| resolve(editor, last)),
            one => Some(one.clone()),
        };
        let last = last.and_then(|last| editor.name_bytes(last.as_name()?));
        if last.as_deref() != Some(b"JPXDecode") || !source.has(editor, image.reference) {
            return false;
        }
        let file = source.view.stream_decoded(image.reference);
        let refusal = file.map(|file| profile.refusal_of_jpeg2000(&file));
        matches!(refusal, Ok(Some(ArchivalRefusal::ImageColour)))
    };
    let images: Vec<&Found> = every.iter().filter(is_as_samples).collect();
    if images.is_empty() {
        return;
    }
    let masks = mask_targets(editor, &every);
    let deflated = |samples: Vec<u8>| Coded::flate(&samples, effort);
    for image in images {
        // What cannot be written so is refused where the file is read again.
        let _ = undo_one(
            editor,
            &source,
            &Job::of(image, &masks),
            usize::MAX,
            &deflated,
        );
    }
}

/// What [`undo`] did.
#[derive(Debug, Default)]
pub(crate) struct UndoneImages {
    /// How many bytes it added to the file.
    pub(crate) added: usize,
    /// The images it left in their codecs, by number, and any other that it
    /// could not read.
    pub(crate) kept: BTreeMap<u32, KeptStreamReason>,
}

/// Why [`undo_one`] leaves an image as it is.
enum Stays {
    /// It is in no image codec, and the writer undoes the filters it has.
    Uncoded,
    /// The file has no room for its samples.
    NoRoom,
    /// They cannot be read, or no stream says of them what the codec does.
    Untouched(UntouchedImageReason),
}

impl From<SampleRefusal> for Stays {
    fn from(refusal: SampleRefusal) -> Stays {
        Stays::Untouched(refusal.into())
    }
}

impl From<UntouchedImageReason> for Stays {
    fn from(reason: UntouchedImageReason) -> Stays {
        Stays::Untouched(reason)
    }
}

// ---------------------------------------------------------------------------
// The sweep.
// ---------------------------------------------------------------------------

/// One image XObject the sweep found.
pub(crate) struct Found {
    pub(crate) reference: ObjRef,
    pub(crate) dict: Dict,
}

impl Found {
    /// Whether it is under a colour-key `/Mask` (8.9.6.4), which names the colours that
    /// are not to be seen of it.
    fn is_colour_keyed(&self, editor: &DocumentEditor) -> bool {
        let mask = self.dict.get(editor.intern(b"Mask"));
        let mask = resolve(editor, mask.unwrap_or(&Object::Null));
        matches!(mask, Object::Array(_))
    }
}

/// Every object in the view's cross-reference table, as far as a sweep goes.
fn objects(view: &CosDocument) -> Vec<ObjRef> {
    view.xref()
        .iter()
        .filter_map(|(number, entry)| match entry {
            XrefEntry::Free { .. } => None,
            XrefEntry::Offset { gen, .. } => Some(ObjRef::new(number, gen)),
            XrefEntry::InStream { .. } => Some(ObjRef::new(number, 0)),
        })
        .take(crate::subset::MAX_SWEPT_OBJECTS)
        .collect()
}

/// Which of DeviceGray, DeviceRGB and DeviceCMYK a dictionary anywhere in the
/// document names a default for (8.6.5.6). The key means that in the
/// `/ColorSpace` of a resource dictionary and nothing anywhere else, so where
/// it stands is not asked, nor which page draws in it.
fn default_spaces(view: &CosDocument) -> [bool; 3] {
    let names = [&b"DefaultGray"[..], b"DefaultRGB", b"DefaultCMYK"].map(|name| view.intern(name));
    let mut found = [false; 3];
    for reference in objects(view) {
        let Ok(object) = view.get(reference) else {
            continue;
        };
        let mut within: Vec<&Object> = vec![&object];
        while let Some(object) = within.pop() {
            if let Some(dict) = object.as_dict() {
                for (found, name) in found.iter_mut().zip(names) {
                    *found |= dict.contains_key(name);
                }
                within.extend(dict.iter().map(|(_, value)| value));
            } else if let Some(items) = object.as_array() {
                within.extend(items);
            }
        }
    }
    found
}

/// Every image XObject in the view's cross-reference table, read through the
/// editor so its names are the editor's.
pub(crate) fn sweep(editor: &DocumentEditor, view: &CosDocument) -> Vec<Found> {
    let doc = editor.document();
    let subtype = doc.intern(b"Subtype");
    let mut found = Vec::new();
    for reference in objects(view) {
        let Some(object) = editor.get(reference) else {
            continue;
        };
        // A stream in the file reads as `Stream`, one the editor wrote as
        // `Dict` (its data lives in the overlay); a plain dictionary that says
        // `/Subtype /Image` is not a stream and fails to decode below, which
        // is reported rather than skipped.
        let Some(dict) = object.as_dict().cloned() else {
            continue;
        };
        let is_image = Resolve::resolve_key(editor, &dict, subtype)
            .as_name()
            .and_then(|n| doc.name_bytes(n))
            .is_some_and(|n| n.as_ref() == b"Image");
        if is_image {
            found.push(Found { reference, dict });
        }
    }
    found
}

/// Which images are another image's `/SMask` or `/Mask`, and which soft masks
/// carry `/Matte` (with their parents).
#[derive(Default)]
pub(crate) struct Masks {
    /// Mask object number to the numbers of the images that name it.
    parents: HashMap<u32, Vec<u32>>,
    /// Images on either side of a `/Matte` relation.
    matte: BTreeSet<u32>,
}

impl Masks {
    /// The object numbers of the masks.
    pub(crate) fn targets(&self) -> impl Iterator<Item = u32> + '_ {
        self.parents.keys().copied()
    }
}

pub(crate) fn mask_targets(editor: &DocumentEditor, images: &[Found]) -> Masks {
    let doc = editor.document();
    let (smask, mask, matte) = (
        doc.intern(b"SMask"),
        doc.intern(b"Mask"),
        doc.intern(b"Matte"),
    );
    let mut masks = Masks::default();
    for image in images {
        for key in [smask, mask] {
            let Some(target) = image.dict.get_ref(key) else {
                continue;
            };
            masks
                .parents
                .entry(target.num)
                .or_default()
                .push(image.reference.num);
            if key == smask {
                let has_matte = editor
                    .get(target)
                    .and_then(|o| o.as_dict().map(|d| d.contains_key(matte)))
                    .unwrap_or(false);
                if has_matte {
                    masks.matte.insert(target.num);
                    masks.matte.insert(image.reference.num);
                }
            }
        }
    }
    masks
}

/// The stream's stored length, as the view reads it.
fn stored_len(view: &CosDocument, reference: ObjRef) -> usize {
    view.stream_raw(reference).map(|raw| raw.len()).unwrap_or(0)
}

// ---------------------------------------------------------------------------
// The walk: where every image is drawn.
// ---------------------------------------------------------------------------

/// How long each axis of an image's unit square is drawn, in points: the
/// shortest or the longest over every placement the walk found
/// ([`MeasuredAt`]), which is all a resolution needs, so that is all that is
/// kept.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Axes {
    x: f64,
    y: f64,
}

impl Axes {
    /// A placement's two axes, where both are finite and not degenerate:
    /// their lengths in default user space, as `images::placement_axes`
    /// measures every placement — the listing's resolutions take theirs
    /// there too.
    fn of(m: &Matrix) -> Option<Axes> {
        let (x, y) = crate::images::placement_axes(&[m.a, m.b, m.c, m.d, m.e, m.f]);
        (x > 0.0 && y > 0.0 && x.is_finite() && y.is_finite()).then_some(Axes { x, y })
    }

    /// The same axes on a page whose unit of default user space is `unit`
    /// seventy-seconds of an inch (7.7.3.3, `/UserUnit`): their lengths in
    /// points of the page as printed, where both still are finite and not
    /// degenerate. A unit of 1 leaves them as they are.
    fn on_page(self, unit: f64) -> Option<Axes> {
        let (x, y) = (self.x * unit, self.y * unit);
        (x > 0.0 && y > 0.0 && x.is_finite() && y.is_finite()).then_some(Axes { x, y })
    }

    /// What an image drawn at both is measured by.
    fn with(self, other: &Axes, at: MeasuredAt) -> Axes {
        Axes {
            x: at.of(self.x, other.x),
            y: at.of(self.y, other.y),
        }
    }
}

/// Image object number to what it is measured by.
type Placements = BTreeMap<u32, Axes>;

/// Interprets every page and every annotation appearance, recording what each
/// image's placements measure it by.
fn walk(
    view: &Arc<CosDocument>,
    at: MeasuredAt,
    work: Option<&Arc<crate::stats::Work>>,
) -> Placements {
    // One operation, so that a stream two pages draw is decoded once.
    let op = Operation::new(work.cloned());
    let mut device = Placer::over(PageResources::unscoped(view, op.clone()), at);
    for page in crate::stats::pages(view, work) {
        // Its content and its annotations' appearances are measured on it.
        device.unit = page.user_unit;
        let content = crate::stats::content(view, &page, work);
        let scope = PageResources::new_in(view, &page, None, op.clone());
        device.run(&content, Matrix::IDENTITY, Arc::new(scope));
        for (content, resources, matrix) in appearances(view, page.reference, work) {
            // 7.8.3: one that brings none names things in the page's.
            let around = page.resources.as_deref().cloned();
            let resources = resources.or(around).unwrap_or_default();
            let scope = PageResources::from_dict_in(view, resources, None, op.clone());
            device.run(&content, matrix, Arc::new(scope));
        }
        device.end_page();
    }
    device.placements
}

/// The most ways of laying it on the page a tiling pattern's cell is walked
/// in as they are ([`Placer::walk_cell`]); past them it is walked at a scale
/// past each of the others, a power of two, of which there are few.
const MAX_CELL_ORIGINS: usize = 16;

/// The device: an image's placement is the CTM at its `Do`.
///
/// An image is named in the scope of the content that draws it, so the device
/// keeps that scope and changes it where the interpreter changes its own: at
/// a form, a soft mask's group and a Type 3 glyph's procedure that bring
/// `/Resources`, and at a tiling pattern's cell, which it walks itself where
/// something is painted with the pattern.
struct Placer {
    /// The scope the content being run names its resources in.
    scope: Arc<PageResources>,
    /// The scopes around it, outermost first: one entry for each form, group
    /// and procedure being run, `None` for one that brought none of its own.
    outer: Vec<Option<Arc<PageResources>>>,
    placements: Placements,
    /// Which of an image's placements measures it.
    at: MeasuredAt,
    /// The `/UserUnit` of the page being walked.
    unit: f64,
    /// How many tiling cells the content being run lies within.
    cells: u32,
    /// The pattern each name painted with selects in a scope, told by its
    /// [`PageResources::scope_id`], so that a page of a thousand fills reads
    /// its pattern once.
    patterns: HashMap<(usize, Vec<u8>), Option<Arc<CellWalk>>>,
    /// How each cell has been laid on the page so far, and within how many
    /// others: by the pattern, and the scope its content named resources in,
    /// or `usize::MAX` for its own.
    walked: BTreeMap<(ObjRef, usize), Vec<(u32, Stretch)>>,
    /// The scopes the two maps tell apart, held so that none is ever another
    /// at the same address.
    held: Vec<Arc<PageResources>>,
    /// Which streams can draw nothing the walk places.
    idle: Arc<Idle>,
}

impl Placer {
    fn over(scope: PageResources, at: MeasuredAt) -> Placer {
        Placer {
            scope: Arc::new(scope),
            outer: Vec::new(),
            placements: BTreeMap::new(),
            at,
            unit: 1.0,
            cells: 0,
            patterns: HashMap::new(),
            walked: BTreeMap::new(),
            held: Vec::new(),
            idle: Arc::default(),
        }
    }

    /// Runs `content` in `scope` from `ctm`, placing every image it draws.
    fn run(&mut self, content: &[u8], ctm: Matrix, scope: Arc<PageResources>) {
        let outer = std::mem::replace(&mut self.scope, Arc::clone(&scope));
        let answers = Scope {
            inner: scope,
            idle: Arc::clone(&self.idle),
        };
        interpret(content, ctm, self, &answers);
        self.scope = outer;
    }

    /// Lets go of what only the page just walked names: its scopes, and the
    /// cells walked in them. A cell in its own `/Resources` is one cell on
    /// every page.
    fn end_page(&mut self) {
        self.patterns.clear();
        self.walked.retain(|(_, scope), _| *scope == usize::MAX);
        self.held.clear();
    }

    /// Changes to the scope content brings with it, where it brings one.
    fn enter(&mut self, nested: Option<Arc<PageResources>>) {
        self.outer
            .push(nested.map(|scope| std::mem::replace(&mut self.scope, scope)));
    }

    /// Changes back to the scope around the content that has ended.
    fn leave(&mut self) {
        if let Some(Some(outer)) = self.outer.pop() {
            self.scope = outer;
        }
    }

    /// The tiling pattern `name` selects in the current scope.
    fn pattern(&mut self, name: &[u8]) -> Option<Arc<CellWalk>> {
        let key = (self.scope.scope_id(), name.to_vec());
        if let Some(read) = self.patterns.get(&key) {
            return read.clone();
        }
        let read = self.scope.cell_walk(name).map(Arc::new);
        self.held.push(Arc::clone(&self.scope));
        self.patterns.insert(key, read.clone());
        read
    }

    /// Walks the cell of the tiling pattern `name` selects in the current
    /// scope as `state` paints with it, placing every image it draws: its
    /// content run from the cell at pattern space's origin, `/Matrix` onto
    /// the pattern space of the stream that paints (8.7.2), in the pattern's
    /// own `/Resources` or the painting scope (8.7.3.2). The other cells of
    /// the lattice are that one moved, which no resolution tells apart.
    ///
    /// A cell lies on the page once for each way something is painted with
    /// it, and only the finest placement counts, or the largest
    /// ([`MeasuredAt`]), so it is walked again only where an earlier walk was
    /// not as fine, or as large, in every direction. Forms of a thousand
    /// scales could still ask for a thousand walks, so past
    /// [`MAX_CELL_ORIGINS`] one at an even scale, no coarser in any direction
    /// than the one asked for, or no finer, stands for it and for all after it
    /// that are no further out. Where the pattern keeps its proportions an
    /// image is then taken to be drawn finer than it is, by less than twice, and
    /// is left with fewer samples than it might have; or larger, by as much, and
    /// is left with more.
    fn walk_cell(&mut self, name: &[u8], state: &GraphicsState) {
        // The renderer nests patterns no deeper.
        if self.cells >= tinker_pdf_render::MAX_PATTERN_DEPTH {
            return;
        }
        let Some(cell) = self.pattern(name) else {
            return;
        };
        let mut origin = cell.tiling.matrix.then(&state.pattern_space);
        if !origin.is_finite() {
            return;
        }
        let scope = match cell.own {
            Some(_) => usize::MAX,
            None => self.scope.scope_id(),
        };
        let (depth, at) = (self.cells, self.at);
        let walks = self.walked.entry((cell.reference, scope)).or_default();
        let known = |walks: &[(u32, Stretch)], stretch: &Stretch| {
            walks.iter().any(|(within, seen)| {
                *within <= depth
                    && match at {
                        MeasuredAt::Smallest => seen.is_within(stretch),
                        MeasuredAt::Largest => stretch.is_within(seen),
                    }
            })
        };
        let mut stretch = Stretch::of(&origin, self.unit);
        if known(walks, &stretch) {
            return;
        }
        if walks.len() >= MAX_CELL_ORIGINS {
            let even = match at {
                MeasuredAt::Smallest => Stretch::least(&origin),
                MeasuredAt::Largest => Stretch::most(&origin),
            };
            if even == 0.0 {
                return;
            }
            origin = Matrix::scale(even, even);
            stretch = Stretch::of(&origin, self.unit);
            if known(walks, &stretch) {
                return;
            }
        }
        walks.push((depth, stretch));
        #[cfg(test)]
        CELL_WALKS.with(|walks| walks.set(walks.get() + 1));
        let within = cell.own.clone().unwrap_or_else(|| Arc::clone(&self.scope));
        self.cells += 1;
        self.run(&cell.content, origin, within);
        self.cells -= 1;
    }
}

#[cfg(test)]
thread_local! {
    /// How many tiling cells [`Placer::walk_cell`] has walked on this thread,
    /// for the test that holds it to few.
    static CELL_WALKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// What a transform does to lengths: `M · Mᵀ` of its two rows, in which a
/// vector `v` comes out `√(v · M Mᵀ · vᵀ)` long.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Stretch {
    xx: f64,
    xy: f64,
    yy: f64,
}

impl Stretch {
    /// `m`'s, on a page of `unit` seventy-seconds of an inch to a unit.
    fn of(m: &Matrix, unit: f64) -> Stretch {
        let (a, b, c, d) = (m.a * unit, m.b * unit, m.c * unit, m.d * unit);
        Stretch {
            xx: a * a + b * b,
            xy: a * c + b * d,
            yy: c * c + d * d,
        }
    }

    /// Whether no vector comes out of this transform longer than it comes out
    /// of `other`, to a part in a thousand million, which is what a turn of
    /// the page costs in rounding: whether what is left of `other`'s form
    /// after this one's is taken from it is negative nowhere.
    fn is_within(&self, other: &Stretch) -> bool {
        const SLACK: f64 = 1.0 + 1e-9;
        let (xx, xy, yy) = (
            other.xx * SLACK - self.xx,
            other.xy * SLACK - self.xy,
            other.yy * SLACK - self.yy,
        );
        xx >= 0.0 && yy >= 0.0 && xx * yy >= xy * xy
    }

    /// The length of the longest vector `m` makes of a unit one.
    fn longest(m: &Matrix) -> f64 {
        let Stretch { xx, xy, yy } = Stretch::of(m, 1.0);
        ((xx + yy + ((xx - yy) * (xx - yy) + 4.0 * xy * xy).sqrt()) / 2.0).sqrt()
    }

    /// The length of the shortest vector `m` makes of a unit one, rounded
    /// down to a power of two: 0 for a transform that flattens the plane.
    fn least(m: &Matrix) -> f64 {
        let least = (m.a * m.d - m.b * m.c).abs() / Stretch::longest(m);
        if !least.is_normal() {
            return 0.0;
        }
        // The significand of a double is its low 52 bits.
        f64::from_bits(least.to_bits() >> 52 << 52)
    }

    /// The length of the longest, rounded up to one: 0 for a transform that
    /// makes a point of the plane.
    fn most(m: &Matrix) -> f64 {
        let longest = Stretch::longest(m);
        if !longest.is_normal() {
            return 0.0;
        }
        let below = f64::from_bits(longest.to_bits() >> 52 << 52);
        if below < longest {
            below * 2.0
        } else {
            below
        }
    }
}

impl Device for Placer {
    fn draw_image(&mut self, image: &ImageRef, state: &GraphicsState) {
        let drawn = if image.inline {
            None
        } else {
            self.scope.xobject(&image.name)
        };
        // 8.9.6.2: a stencil mask is painted in the current colour, which a
        // pattern can be. An inline image is taken for one: of one that is
        // not, the images its pattern draws are measured where they are not
        // drawn, and no coarser or no smaller than they are elsewhere.
        if let Some(name) = &state.fill_pattern {
            let stencil = |(dict, _): &(Dict, ObjRef)| self.scope.is_stencil(dict);
            if image.inline || drawn.as_ref().is_some_and(stencil) {
                self.walk_cell(name, state);
            }
        }
        let Some((_, reference)) = drawn else {
            return;
        };
        // A placement that draws nothing measures nothing.
        let Some(axes) = Axes::of(&state.ctm).and_then(|axes| axes.on_page(self.unit)) else {
            return;
        };
        let at = self.at;
        self.placements
            .entry(reference.num)
            .and_modify(|seen| *seen = seen.with(&axes, at))
            .or_insert(axes);
    }

    // 8.7.3: a tiling pattern's cell draws where a fill, a stroke or a glyph
    // paints with it.
    fn fill_path(&mut self, _path: &[PathSegment], state: &GraphicsState, _even_odd: bool) {
        if let Some(name) = &state.fill_pattern {
            self.walk_cell(name, state);
        }
    }

    fn stroke_path(&mut self, _path: &[PathSegment], state: &GraphicsState) {
        if let Some(name) = &state.stroke_pattern {
            self.walk_cell(name, state);
        }
    }

    fn show_glyph(&mut self, _glyph: &Glyph, state: &GraphicsState) {
        let mode = state.text.render_mode;
        if let Some(name) = state.fill_pattern.as_ref().filter(|_| mode.fills()) {
            self.walk_cell(name, state);
        }
        if let Some(name) = state.stroke_pattern.as_ref().filter(|_| mode.strokes()) {
            self.walk_cell(name, state);
        }
    }

    fn begin_form(&mut self, _id: u64, name: &[u8]) -> bool {
        self.enter(FontSource::form_scope(&*self.scope, name));
        true
    }

    fn end_form(&mut self, _id: u64) {
        self.leave();
    }

    // 11.6.5.2: a soft mask's group is drawn at the `gs` that installs it, by
    // the transform in force there, and accepting it is what runs it. One
    // that can draw nothing the walk places is declined, unless a pattern it
    // inherits is what it could paint with.
    fn begin_soft_mask(
        &mut self,
        mask: &MaskGroup,
        _bbox: &[PathSegment],
        state: &GraphicsState,
    ) -> bool {
        let form = &mask.form;
        let inherits = state.fill_pattern.is_some() || state.stroke_pattern.is_some();
        if form.stream == 0 || !(inherits || self.idle.can_place(form.stream, &form.content)) {
            return false;
        }
        self.enter(FontSource::mask_scope(&*self.scope, form.stream));
        true
    }

    fn end_soft_mask(&mut self) {
        self.leave();
    }

    // Table 121: a glyph's procedure names what its font's own `/Resources`
    // hold where the font has them.
    fn begin_type3_glyph(&mut self, font: u64) {
        self.enter(FontSource::type3_scope(&*self.scope, font));
    }

    fn end_type3_glyph(&mut self) {
        self.leave();
    }
}

/// Which streams the walk has found to draw nothing it places, by the
/// identity their runs carry ([`Form::stream`]), so that a page of glyphs
/// drawn as paths is not interpreted a glyph at a time.
#[derive(Default)]
struct Idle(Mutex<HashMap<u64, bool>>);

impl Idle {
    /// Whether running `content`, the stream `stream` names, can place an
    /// image: whether it names an XObject, shows text, sets a graphics state,
    /// whose soft mask or font can draw one, or paints with a pattern. Told
    /// from its operators, an inline image's data passed over (8.9.7).
    fn can_place(&self, stream: u64, content: &[u8]) -> bool {
        let Ok(mut told) = self.0.lock() else {
            return true;
        };
        *told.entry(stream).or_insert_with(|| {
            let mut tokens = Tokenizer::new(content);
            while let Some(token) = tokens.next_token() {
                let Token::Operator(operator) = token else {
                    continue;
                };
                match operator.as_slice() {
                    b"Do" | b"gs" | b"scn" | b"SCN" | b"Tj" | b"TJ" | b"'" | b"\"" => return true,
                    b"BI" => {
                        let data = tinker_pdf_content::interpret::skip_inline_image(tokens.rest());
                        tokens.seek(tokens.position().saturating_add(data));
                    }
                    _ => {}
                }
            }
            false
        })
    }
}

/// What the walk answers the interpreter with: the scope the content names its
/// resources in ([`PageResources`]), as far as what is asked can draw an image
/// or say how large one is drawn.
///
/// Colour and optional content are not answered, so that every layer is
/// walked, whichever a reader shows; and of text only what an image is drawn
/// by. A glyph of any font but a Type 3 one draws none itself, but the pattern
/// it is painted with can, and no font is read to say where along the line it
/// stands: one blank glyph stands for the string. A Type 3 glyph's procedure
/// is content, and is run once a string for each code in it; of the codes
/// whose procedures place nothing, one stands for them all, with [`PAINTED`]
/// for its procedure.
struct Scope {
    inner: Arc<PageResources>,
    idle: Arc<Idle>,
}

/// The code of the glyph [`Scope::decode`] has stand for a string of a font
/// whose glyphs are not content. A Type 3 font's codes are bytes.
const BLANK: u32 = u32::MAX;

/// The procedure of a glyph that is paths and no more: a square filled and
/// stroked, which lays the pattern its text is painted with where the glyph's
/// own paths would, whatever the text's rendering mode (9.3.6).
const PAINTED: &[u8] = b"0 0 1 1 re B";

impl Scope {
    /// The answers of the scope content brings with it.
    fn nested(&self, inner: Arc<PageResources>) -> Arc<Scope> {
        Arc::new(Scope {
            inner,
            idle: Arc::clone(&self.idle),
        })
    }

    /// Whether running a glyph's procedure can place an image.
    fn places(&self, glyph: &Type3Glyph) -> bool {
        self.idle.can_place(glyph.stream, &glyph.content)
    }
}

impl FontSource for Scope {
    fn limits(&self) -> tinker_pdf_content::ContentLimits {
        FontSource::limits(&*self.inner)
    }

    fn decode(&self, font: &[u8], bytes: &[u8]) -> Vec<(u32, String, f64)> {
        let glyph = |code: u32| (code, String::new(), 0.0);
        if !self.inner.is_type3_font(font) {
            return bytes.first().map(|_| glyph(BLANK)).into_iter().collect();
        }
        let mut codes = bytes.to_vec();
        codes.sort_unstable();
        codes.dedup();
        let mut stands = false;
        codes.retain(
            |code| match FontSource::type3_glyph(&*self.inner, font, u32::from(*code)) {
                Some(glyph) => self.places(&glyph) || !std::mem::replace(&mut stands, true),
                None => false,
            },
        );
        codes.into_iter().map(u32::from).map(glyph).collect()
    }

    fn vertical_metrics(&self, _font: &[u8], _code: u32) -> (f64, f64, f64) {
        (0.0, 0.0, 0.0)
    }

    /// A form as plain content: the clip of its `/BBox` and the group it is
    /// composited as change no image's size.
    fn form(&self, name: &[u8]) -> Option<Form> {
        Some(Form {
            bbox: None,
            group: None,
            ..FontSource::form(&*self.inner, name)?
        })
    }

    fn form_scope(&self, name: &[u8]) -> Option<Arc<Self>> {
        FontSource::form_scope(&*self.inner, name).map(|scope| self.nested(scope))
    }

    fn mask_scope(&self, stream: u64) -> Option<Arc<Self>> {
        FontSource::mask_scope(&*self.inner, stream).map(|scope| self.nested(scope))
    }

    fn type3_scope(&self, font: u64) -> Option<Arc<Self>> {
        FontSource::type3_scope(&*self.inner, font).map(|scope| self.nested(scope))
    }

    fn type3_glyph(&self, font: &[u8], code: u32) -> Option<Type3Glyph> {
        if code == BLANK {
            return None;
        }
        let mut glyph = FontSource::type3_glyph(&*self.inner, font, code)?;
        if !self.places(&glyph) {
            glyph.content = PAINTED.to_vec();
        }
        Some(glyph)
    }

    fn ext_g_state(&self, name: &[u8]) -> Option<Arc<StateParameters>> {
        self.inner.ext_g_state(name)
    }

    fn color_components(&self, space: &[u8]) -> Option<usize> {
        self.inner.color_components(space)
    }
}

/// A four-number rectangle under `key`, normalised.
fn rect_of(doc: &CosDocument, dict: &Dict, key: &[u8]) -> Option<[f64; 4]> {
    let Rect { x0, y0, x1, y1 } = Rect::read(doc, dict, doc.intern(key))?;
    Some([x0, y0, x1, y1])
}

/// Every appearance stream of every annotation on a page — each state of
/// `/AP /N` — with its resources and the transform 12.5.5 draws it through,
/// each decode counted into `work` when the save is counting.
fn appearances(
    view: &CosDocument,
    page: ObjRef,
    work: Option<&Arc<crate::stats::Work>>,
) -> Vec<(Vec<u8>, Option<Dict>, Matrix)> {
    let mut out = Vec::new();
    let Ok(page) = view.get(page) else {
        return out;
    };
    let Some(page) = page.as_dict() else {
        return out;
    };
    let annots = view.resolve_key(page, view.intern(b"Annots"));
    let Some(annots) = annots.as_array() else {
        return out;
    };
    for annot in annots.iter().take(crate::annotations::MAX_ANNOTS) {
        let annot = view.resolve(annot);
        let Some(annot) = annot.as_dict() else {
            continue;
        };
        let Some(rect) = rect_of(view, annot, b"Rect") else {
            continue;
        };
        let ap = view.resolve_key(annot, view.intern(b"AP"));
        let Some(ap) = ap.as_dict() else {
            continue;
        };
        let Some(normal) = ap.get(view.intern(b"N")) else {
            continue;
        };
        for (_, stream) in streams_of(view, normal) {
            let Ok(object) = view.get(stream) else {
                continue;
            };
            let Some(dict) = object.as_dict() else {
                continue;
            };
            let Ok(content) = crate::stats::decoded(view, stream, work) else {
                continue;
            };
            let matrix = matrix_at(view, dict, view.intern(b"Matrix")).unwrap_or(Matrix::IDENTITY);
            let Some(bbox) = rect_of(view, dict, b"BBox") else {
                continue;
            };
            let resources = view.resolve_key(dict, Name::RESOURCES).as_dict().cloned();
            if let Some(placed) = appearance_matrix(rect, bbox, &matrix) {
                out.push((content, resources, matrix.then(&placed)));
            }
        }
    }
    out
}

/// 12.5.5's algorithm: the box transformed by `/Matrix`, its bounding
/// rectangle, and the scale-and-translate `A` that maps that onto `/Rect`.
fn appearance_matrix(rect: [f64; 4], bbox: [f64; 4], matrix: &Matrix) -> Option<Matrix> {
    let corners = [
        matrix.apply(bbox[0], bbox[1]),
        matrix.apply(bbox[2], bbox[1]),
        matrix.apply(bbox[2], bbox[3]),
        matrix.apply(bbox[0], bbox[3]),
    ];
    let (mut x0, mut y0, mut x1, mut y1) = (
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    );
    for (x, y) in corners {
        x0 = x0.min(x);
        y0 = y0.min(y);
        x1 = x1.max(x);
        y1 = y1.max(y);
    }
    let (w, h) = (x1 - x0, y1 - y0);
    if !(w > 0.0 && h > 0.0 && w.is_finite() && h.is_finite()) {
        return None;
    }
    let sx = (rect[2] - rect[0]) / w;
    let sy = (rect[3] - rect[1]) / h;
    let a = Matrix {
        a: sx,
        b: 0.0,
        c: 0.0,
        d: sy,
        e: rect[0] - x0 * sx,
        f: rect[1] - y0 * sy,
    };
    a.is_finite().then_some(a)
}

// ---------------------------------------------------------------------------
// One image.
// ---------------------------------------------------------------------------

/// What every image of a pass is recoded by.
struct Pass<'a> {
    recoding: &'a ImageRecoding,
    /// How far the save has Flate look.
    effort: DeflateLevel,
    /// The resolution asked for, where one that can be given was.
    max_ppi: Option<f64>,
    source: Source,
}

/// Where images are read to be written again.
pub(crate) struct Source {
    view: Arc<CosDocument>,
    /// Whether it is the document as an editor has it, and not as it was opened.
    is_edited: bool,
    /// The reader of every image, one operation's, so that a profile or a
    /// globals stream two images share is decoded once.
    reader: PageResources,
    /// Which device spaces a dictionary of the document defines a default
    /// for ([`default_spaces`]), looked for at the first image that names no
    /// space of its own.
    defaults: OnceCell<[bool; 3]>,
}

impl Source {
    /// The document `editor` edits, counting into `work`, a JPEG 2000 image of
    /// it decoded on the threads `parallelism` names.
    fn of(
        editor: &DocumentEditor,
        work: Option<&Arc<crate::stats::Work>>,
        parallelism: Parallelism,
    ) -> Source {
        // The editor's own objects resolve in the view, so an image or a page
        // it added is swept and walked like one the file had. A view that will
        // not open is a defect in the writer or the reader rather than in the
        // input; the file as opened is the fallback, and its images are still
        // swept, all but those the editor changed, whose samples that file
        // does not have.
        let operation = || Operation::new(work.cloned()).on(parallelism);
        Source::edited(editor, operation()).unwrap_or_else(|| Source::opened(editor, operation()))
    }

    /// The document as `editor` was opened with, read by `operation`.
    pub(crate) fn opened(editor: &DocumentEditor, operation: Operation) -> Source {
        Source::over(editor.shared_document(), false, operation)
    }

    /// The document as `editor` has it now, read by `operation`; `None` where that does
    /// not open.
    pub(crate) fn edited(editor: &DocumentEditor, operation: Operation) -> Option<Source> {
        Some(Source::over(editor.view().ok()?, true, operation))
    }

    fn over(view: Arc<CosDocument>, is_edited: bool, operation: Operation) -> Source {
        Source {
            reader: PageResources::unscoped(&view, operation),
            view,
            is_edited,
            defaults: OnceCell::new(),
        }
    }

    /// The inline image (8.9.7) of the entries `dict` and the samples `data`, both as they
    /// are written, whose colour space is named in `resources`.
    pub(crate) fn inline(
        &self,
        resources: &Dict,
        dict: &[u8],
        data: &[u8],
    ) -> Option<crate::PageImage> {
        let resources = Some(Arc::new(resources.clone()));
        let scope = PageResources::over(&self.view, resources, None, Operation::new(None));
        scope.extract_inline(dict, data)
    }

    /// Whether what it reads of `image` is what the editor has of it.
    fn has(&self, editor: &DocumentEditor, image: ObjRef) -> bool {
        self.is_edited || !editor.has_changed(image)
    }

    /// Whether the document defines a default colour space for the device
    /// space of `components` components.
    fn remaps(&self, components: u8) -> bool {
        let defaults = self.defaults.get_or_init(|| default_spaces(&self.view));
        match components {
            1 => defaults[0],
            3 => defaults[1],
            _ => defaults[2],
        }
    }
}

struct Job<'a> {
    image: &'a Found,
    placed: Option<Axes>,
    is_mask: bool,
    matte: bool,
}

impl<'a> Job<'a> {
    /// `image` among those `masks` are of, wherever it is drawn.
    fn of(image: &'a Found, masks: &Masks) -> Job<'a> {
        Job {
            image,
            placed: None,
            is_mask: masks.parents.contains_key(&image.reference.num),
            matte: masks.matte.contains(&image.reference.num),
        }
    }
}

/// What an image's samples are, and how its rows lie.
struct Layout {
    width: u32,
    height: u32,
    /// Bits a sample takes.
    bits: u8,
    /// Bits of it that are the image's: fewer than `bits` for a JPEG of
    /// twelve.
    precision: u8,
    components: u8,
    indexed: bool,
    colour_key: bool,
}

impl Layout {
    fn of(image: &ImageSamples, colour_key: bool) -> Layout {
        Layout {
            width: image.width,
            height: image.height,
            bits: image.bits_per_component,
            precision: image.precision,
            components: image.components,
            indexed: matches!(image.color_space, Some(ImageSpace::Indexed { .. })),
            // 8.9.6.4: a stencil has no colours to key.
            colour_key: colour_key && !image.stencil,
        }
    }

    /// An image's own opacity, one value a pixel beside its samples.
    fn of_opacity(&self) -> Layout {
        Layout {
            components: 1,
            indexed: false,
            colour_key: false,
            ..*self
        }
    }

    /// Bytes in one row, 8.9.3: rows start on byte boundaries.
    fn stride(&self) -> usize {
        (self.width as usize)
            .saturating_mul(usize::from(self.components))
            .saturating_mul(usize::from(self.bits))
            .div_ceil(8)
    }

    fn bilevel(&self) -> bool {
        self.bits == 1 && self.components == 1
    }
}

/// What the pass does to an image.
struct Plan {
    target: Target,
    /// What its samples are brought down to first, where they are.
    resize: Option<Resize>,
    /// Why the resolution asked for was not given to it.
    resolution_kept: Option<UntouchedImageReason>,
}

/// What a resample makes of an image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Resize {
    /// The mean of each block of so many samples by so many rows.
    Blocks(u32, u32),
    /// So many samples by so many rows, by this filter.
    Fitted(u32, u32, Filter),
}

impl Resize {
    /// What leaves an image that is measured by `placed` no finer there than
    /// `max_ppi`: nothing, where it is none, or none than the threshold.
    fn of(recoding: &ImageRecoding, layout: &Layout, placed: Axes, max_ppi: f64) -> Option<Resize> {
        if let Some(threshold) = recoding.threshold_ppi {
            // To a part in 10^9, as [`reduction`] reads a ratio: 300 ppi is no
            // finer than 300 for a last ulp.
            let finer = |ppi: f64| ppi - ppi * 1e-9 > threshold;
            let (x, y) = resolution(layout, placed);
            if !finer(x) && !finer(y) {
                return None;
            }
        }
        let filter = match recoding.resampling {
            Resampling::Box => {
                let (fx, fy) = reduction(layout, placed, max_ppi);
                return ((fx, fy) != (1, 1)).then_some(Resize::Blocks(fx, fy));
            }
            Resampling::Average => Filter::Area,
            Resampling::Bicubic => Filter::Cubic,
        };
        let (width, height) = fitted_size(layout, placed, max_ppi);
        let fewer = (width, height) != (layout.width, layout.height);
        fewer.then_some(Resize::Fitted(width, height, filter))
    }
}

/// What the recoding does to an image whose samples are as `layout` says, or
/// why it does nothing.
fn plan(pass: &Pass<'_>, job: &Job<'_>, layout: &Layout) -> Result<Plan, UntouchedImageReason> {
    // The resolution, or why it is kept.
    let mut resolution_kept = None;
    let mut resize = None;
    if let Some(max_ppi) = pass.max_ppi {
        let refusal = if layout.bilevel() {
            Some(UntouchedImageReason::Bilevel)
        } else if layout.indexed {
            Some(UntouchedImageReason::Indexed)
        } else if layout.bits != 8 {
            Some(UntouchedImageReason::Depth {
                bits: layout.precision,
            })
        } else if layout.colour_key {
            Some(UntouchedImageReason::ColourKeyMask)
        } else if job.matte {
            Some(UntouchedImageReason::Matte)
        } else {
            None
        };
        match (refusal, job.placed) {
            (Some(reason), _) => resolution_kept = Some(reason),
            (None, None) => resolution_kept = Some(UntouchedImageReason::Unplaced),
            (None, Some(placed)) => {
                resize = Resize::of(pass.recoding, layout, placed, max_ppi);
            }
        }
    }

    // The coding.
    let target = if layout.bilevel() {
        match pass.recoding.bilevel {
            BilevelCodec::Keep => None,
            BilevelCodec::Flate => Some(Target::Flate),
            BilevelCodec::CcittG4 => Some(Target::CcittG4),
            BilevelCodec::Jbig2Generic => Some(Target::Jbig2 { symbols: false }),
            BilevelCodec::Jbig2Symbols => Some(Target::Jbig2 { symbols: true }),
        }
    } else {
        match pass.recoding.continuous {
            ContinuousCodec::Keep => resize.map(|_| Target::Flate),
            ContinuousCodec::Flate => Some(Target::Flate),
            // Coverage is coded losslessly whatever the picture codec is.
            ContinuousCodec::Jpeg(_) if job.is_mask => Some(Target::Flate),
            ContinuousCodec::Jpeg(tables) => {
                if layout.indexed {
                    return Err(UntouchedImageReason::Indexed);
                }
                if layout.bits != 8 {
                    return Err(UntouchedImageReason::Depth {
                        bits: layout.precision,
                    });
                }
                if !matches!(layout.components, 1 | 3) {
                    return Err(UntouchedImageReason::Components {
                        count: layout.components,
                    });
                }
                if layout.colour_key {
                    return Err(UntouchedImageReason::ColourKeyMask);
                }
                Some(Target::Jpeg {
                    tables,
                    process: pass.recoding.jpeg_process,
                    huffman: pass.recoding.jpeg_huffman,
                })
            }
        }
    };
    match target {
        Some(target) => Ok(Plan {
            target,
            resize,
            resolution_kept,
        }),
        // Nothing to code it as: a resample that was asked for and refused
        // is the answer, and `NotAsked` only when nothing was.
        None => Err(resolution_kept.unwrap_or(UntouchedImageReason::NotAsked)),
    }
}

/// Why an image an image codec coded has to stay in it: what the page reads of
/// the codec's own that no stream of samples says, or reads another way of a
/// stream than of the codec.
fn held_by_its_codec(
    source: &Source,
    image: &ImageSamples,
    layout: &Layout,
) -> Result<(), UntouchedImageReason> {
    let device = matches!(
        image.color_space,
        None | Some(ImageSpace::DeviceGray | ImageSpace::DeviceRgb)
    );
    match image.codec {
        // A colour key is of the depth a codestream was coded in, which its
        // samples are scaled from, and on a stream of the depth they have.
        SampleCodec::Jpx if layout.colour_key => {
            return Err(UntouchedImageReason::ColourKeyMask);
        }
        // 8.9.5.1 has no depth of twelve bits, and a lossless frame's sixteen are
        // drawn by their high byte.
        SampleCodec::Dct if layout.bits != 8 => {
            return Err(UntouchedImageReason::Depth {
                bits: layout.precision,
            });
        }
        // A codestream's sixteen bits in a device space are drawn by their
        // high byte, and a stream's by the byte nearest them.
        SampleCodec::Jpx if layout.bits == 16 && device && layout.components != 4 => {
            return Err(UntouchedImageReason::Depth { bits: 16 });
        }
        _ => {}
    }
    if !image.space_stated && !image.stencil && source.remaps(layout.components) {
        return Err(UntouchedImageReason::UnstatedSpace);
    }
    Ok(())
}

/// The opacity a JPEG 2000 image brings that the page masks it by
/// ([`ImageOpacity::smask_in_data`]), where a soft mask says the same.
fn own_opacity<'a>(
    editor: &DocumentEditor,
    job: &Job<'_>,
    image: &'a ImageSamples,
) -> Result<Option<&'a ImageOpacity>, UntouchedImageReason> {
    let Some(opacity) = &image.opacity else {
        return Ok(None);
    };
    let read = match opacity.smask_in_data {
        // Table 89: the page passes over it.
        None | Some(0) => return Ok(None),
        Some(read) => read,
    };
    // Colour multiplied by its opacity already is divided by it again, which
    // a stream's is not; an image masked by a soft mask of its own as well is
    // drawn through both, and one that is a mask has no soft mask to take.
    let masked = matches!(
        resolve(
            editor,
            job.image
                .dict
                .get(editor.intern(b"SMask"))
                .unwrap_or(&Object::Null)
        ),
        Object::Dict(_) | Object::Stream(_)
    );
    if read == 2 || opacity.premultiplied || masked || job.is_mask {
        return Err(UntouchedImageReason::Opacity);
    }
    Ok(Some(opacity))
}

/// How much of each sample of an image shows through the mask it names, an `/SMask`
/// (11.6.5.3) or else a stencil `/Mask` (8.9.6.3): the mean of the mask over the place of the
/// sample. `None` where it names none that reads, which masks nothing.
fn shown_through(
    editor: &DocumentEditor,
    source: &Source,
    job: &Job<'_>,
    layout: &Layout,
) -> Option<Vec<u8>> {
    let named = |key: &[u8]| editor.stream_named(job.image.dict.get(editor.intern(key))?);
    let soft = named(b"SMask");
    let mask = soft.or_else(|| named(b"Mask"))?;
    let read = source.reader.image_samples_if(mask, |frame| {
        let indexed = matches!(frame.color_space, Some(ImageSpace::Indexed { .. }));
        let is_mask = frame.components == 1 && !indexed && frame.stencil == soft.is_none();
        is_mask.then_some(()).ok_or(SampleRefusal::NotAnImage)
    });
    let mask = read.ok()?;
    let (low, high) = mask.decode.first().copied().unwrap_or((0.0, 1.0));
    let most = f64::from((1u32 << mask.precision.min(16)) - 1).max(1.0);
    let shows = |value: u16| {
        let decoded = low + f64::from(value) / most * (high - low);
        // A stencil paints where it decodes to 0 (8.9.6.2).
        let shows = match soft {
            Some(_) => decoded,
            None => 1.0 - decoded,
        };
        (shows.clamp(0.0, 1.0) * 255.0).round() as u8
    };
    let (width, bits) = (mask.width as usize, mask.bits_per_component);
    let rows = mask
        .samples
        .chunks_exact(Layout::of(&mask, false).stride().max(1));
    let samples: Vec<u8> = rows
        .flat_map(|row| (0..width).map(|x| shows(sample_at(row, x, bits))))
        .collect();
    let raster = Raster {
        samples: &samples,
        opacity: None,
        width: mask.width,
        height: mask.height,
        components: 1,
    };
    let size = (layout.width, layout.height);
    Some(resample::fitted(&raster, size, Filter::Area))
}

/// The samples as they are coded: brought down as `resize` says, each weighing by how much of
/// it `shows` where that is not all, or as they are.
fn reduced<'a>(
    layout: &Layout,
    samples: &'a [u8],
    shows: Option<&[u8]>,
    resize: Option<Resize>,
) -> (Layout, Cow<'a, [u8]>) {
    let Some(resize) = resize else {
        return (Layout { ..*layout }, Cow::Borrowed(samples));
    };
    let raster = Raster {
        samples,
        opacity: shows,
        width: layout.width,
        height: layout.height,
        components: layout.components,
    };
    let (width, height, samples) = match resize {
        Resize::Blocks(fx, fy) => resample::blocks(&raster, (fx, fy)),
        Resize::Fitted(width, height, filter) => {
            let samples = resample::fitted(&raster, (width, height), filter);
            (width, height, samples)
        }
    };
    let layout = Layout {
        width,
        height,
        ..*layout
    };
    (layout, Cow::Owned(samples))
}

fn recode_one(
    editor: &mut DocumentEditor,
    pass: &Pass<'_>,
    job: &Job<'_>,
) -> Result<Recoded, UntouchedImageReason> {
    let reference = job.image.reference;
    let source = &pass.source;
    let colour_key = job.image.is_colour_keyed(editor);
    // What the dictionary and a codec's own header say of an image is enough
    // to tell one there is nothing to do with, and none is decoded to tell it.
    let image = source.reader.image_samples_if(reference, |frame| {
        let layout = Layout::of(frame, colour_key);
        plan(pass, job, &layout)?;
        held_by_its_codec(source, frame, &layout)
    })?;
    let layout = Layout::of(&image, colour_key);
    let Plan {
        target,
        resize,
        resolution_kept,
    } = plan(pass, job, &layout)?;
    held_by_its_codec(source, &image, &layout)?;
    undamaged(&image)?;
    let opacity = own_opacity(editor, job, &image)?;

    let shows = match (resize, opacity) {
        (None, _) => None,
        (Some(_), Some(own)) => Some(Cow::Borrowed(own.samples.as_slice())),
        (Some(_), None) => shown_through(editor, source, job, &layout).map(Cow::Owned),
    };
    let (resized, samples) = reduced(&layout, &image.samples, shows.as_deref(), resize);
    let (coding, coded) = encode(editor, &resized, &samples, target, pass.effort)?;
    // Coverage, coded losslessly beside whatever the picture is coded as.
    let mask = opacity.map(|opacity| {
        let (_, samples) = reduced(&layout.of_opacity(), &opacity.samples, None, resize);
        Coded::flate(&samples, pass.effort)
    });
    let before = stored_len(&source.view, reference);
    let after = coded.stored() + mask.as_ref().map_or(0, Coded::stored);
    let object = if coded.globals.is_empty() {
        0
    } else {
        GLOBALS_OBJECT
    };
    if after + object >= before {
        return Err(UntouchedImageReason::NotSmaller);
    }
    let Beside { soft_mask, globals } = write(editor, job.image, &image, &resized, coded, mask);
    Ok(Recoded {
        image: reference,
        coding,
        size: (layout.width, layout.height),
        resized: (resized.width, resized.height),
        before,
        after,
        resolution_kept,
        soft_mask,
        globals,
    })
}

/// Whether an image codec gave every sample of `image` and had nothing to
/// tolerate to do it.
fn undamaged(image: &ImageSamples) -> Result<(), UntouchedImageReason> {
    if image.codec == SampleCodec::Stream || image.warnings.is_empty() {
        return Ok(());
    }
    Err(UntouchedImageReason::Damaged {
        warnings: image.warnings.clone(),
    })
}

/// The samples of `image`, for a caller that changes some and has [`write_exactly`] write
/// all of them: every other is drawn as before. `is_mask` where another image is masked by
/// it. Its own opacity is among them where the page draws it with that, and no other.
///
/// # Errors
///
/// [`UntouchedImageReason`] for one that no stream of samples draws as its codec does, or
/// whose samples cannot be read.
pub(crate) fn read_exactly(
    editor: &DocumentEditor,
    source: &Source,
    image: &Found,
    is_mask: bool,
) -> Result<ImageSamples, UntouchedImageReason> {
    let colour_key = image.is_colour_keyed(editor);
    let is_told = |frame: &ImageSamples| {
        let layout = Layout::of(frame, colour_key);
        held_by_its_codec(source, frame, &layout)
    };
    let mut samples = source.reader.image_samples_if(image.reference, is_told)?;
    is_told(&samples)?;
    undamaged(&samples)?;
    let job = Job {
        image,
        placed: None,
        is_mask,
        matte: false,
    };
    if own_opacity(editor, &job, &samples)?.is_none() {
        samples.opacity = None;
    }
    Ok(samples)
}

/// Writes `samples`, which [`read_exactly`] read, as the image `found` says: as its object
/// and with its dictionary, but for what that says of how they were coded.
pub(crate) fn write_exactly(editor: &mut DocumentEditor, found: &Found, samples: &ImageSamples) {
    let layout = Layout::of(samples, false);
    let opacity = samples.opacity.as_ref();
    let deflated = |samples: &[u8]| Coded::flate(samples, DeflateLevel::Ratio);
    let mask = opacity.map(|opacity| deflated(&opacity.samples));
    let coded = deflated(&samples.samples);
    write(editor, found, samples, &layout, coded, mask);
}

/// Writes the samples of `job`'s image, coded by `code`, in place of what its codec coded them
/// as, and answers how many bytes that added to the file: no more than `room`.
fn undo_one(
    editor: &mut DocumentEditor,
    source: &Source,
    job: &Job<'_>,
    room: usize,
    code: &dyn Fn(Vec<u8>) -> Coded,
) -> Result<usize, Stays> {
    let reference = job.image.reference;
    let colour_key = job.image.is_colour_keyed(editor);
    let before = stored_len(&source.view, reference);
    // Its frame says how much of the file its samples take, before any is
    // decoded.
    let image = source.reader.image_samples_if(reference, |frame| {
        let layout = Layout::of(frame, colour_key);
        let samples = layout.stride().saturating_mul(layout.height as usize);
        if frame.codec == SampleCodec::Stream {
            return Err(Stays::Uncoded);
        }
        if samples.saturating_sub(before) > room {
            return Err(Stays::NoRoom);
        }
        Ok(held_by_its_codec(source, frame, &layout)?)
    });
    let mut image = image?;
    let layout = Layout::of(&image, colour_key);
    held_by_its_codec(source, &image, &layout)?;
    undamaged(&image)?;
    let is_masked = own_opacity(editor, job, &image)?.is_some();
    let opacity = image.opacity.take().filter(|_| is_masked);
    let mask = opacity.map(|opacity| code(opacity.samples));
    let coded = code(core::mem::take(&mut image.samples));
    let after = coded.stored() + mask.as_ref().map_or(0, Coded::stored);
    let added = after.saturating_sub(before);
    if added > room {
        return Err(Stays::NoRoom);
    }
    write(editor, job.image, &image, &layout, coded, mask);
    Ok(added)
}

#[derive(Clone, Copy)]
enum Target {
    Flate,
    Jpeg {
        tables: JpegTables,
        process: JpegProcess,
        huffman: JpegHuffman,
    },
    CcittG4,
    Jbig2 {
        /// As the shapes the image repeats, where that is shorter than one
        /// region.
        symbols: bool,
    },
}

impl ImageCoding {
    /// The `/Filter` that reads it.
    fn filter(self) -> &'static [u8] {
        match self {
            ImageCoding::Flate => b"FlateDecode",
            ImageCoding::Jpeg => b"DCTDecode",
            ImageCoding::CcittG4 => b"CCITTFaxDecode",
            ImageCoding::Jbig2Generic | ImageCoding::Jbig2Symbols => b"JBIG2Decode",
        }
    }
}

/// Follows references through the editor, a few deep.
fn resolve(editor: &DocumentEditor, object: &Object) -> Object {
    let mut current = object.clone();
    for _ in 0..8 {
        match current {
            Object::Ref(r) => current = editor.get(r).unwrap_or(Object::Null),
            other => return other,
        }
    }
    Object::Null
}

/// The resolution an image is drawn at where it is measured, on each axis.
fn resolution(layout: &Layout, placed: Axes) -> (f64, f64) {
    // A point is 1/72 inch (8.3.2.3) — a unit of default user space, scaled
    // by the page's `/UserUnit` (7.7.3.3) before it reaches here — so an
    // axis drawn `length` points long shows its samples over `length / 72`
    // inches.
    (
        72.0 * f64::from(layout.width) / placed.x,
        72.0 * f64::from(layout.height) / placed.y,
    )
}

/// The most samples each axis holds and is no finer than `max_ppi` where it is
/// measured, at least one and no more than it has.
fn fitted_size(layout: &Layout, placed: Axes, max_ppi: f64) -> (u32, u32) {
    let size = |length: f64, samples: u32| {
        // Within a part in 10^9 of a whole number is that number: four inches
        // at 72 ppi are 288 samples, not 287 because of a last ulp.
        let most = length / 72.0 * max_ppi;
        ((most + most * 1e-9) as u32).min(samples).max(1)
    };
    (size(placed.x, layout.width), size(placed.y, layout.height))
}

/// The whole factor per axis that leaves it no finer than `max_ppi` where it
/// is measured.
fn reduction(layout: &Layout, placed: Axes, max_ppi: f64) -> (u32, u32) {
    let (x, y) = resolution(layout, placed);
    let factor = |ppi: f64, samples: u32| -> u32 {
        // A ratio within a part in 10^9 of a whole number is that number:
        // 12 ppi asked down to 4 is three, not four because of a last ulp.
        let ratio = ppi / max_ppi;
        if !(ratio.is_finite() && ratio > 1.0) {
            return 1;
        }
        let whole = (ratio - ratio * 1e-9).ceil();
        if whole >= f64::from(samples) {
            samples.max(1)
        } else {
            whole.max(1.0) as u32
        }
    };
    (factor(x, layout.width), factor(y, layout.height))
}

/// An image's new stream: what its `/Filter` and its `/DecodeParms` say of
/// it, and its bytes.
struct Coded {
    /// The filter that reads it, where its bytes are not the samples.
    filter: Option<&'static [u8]>,
    data: Vec<u8>,
    parms: Dict,
    /// The segments its `/DecodeParms` names in a stream of their own
    /// (7.4.7's `/JBIG2Globals`), or nothing where it names none.
    globals: Vec<u8>,
}

impl Coded {
    /// The samples as they are.
    fn plain(samples: Vec<u8>) -> Coded {
        Coded {
            filter: None,
            data: samples,
            parms: Dict::new(),
            globals: Vec::new(),
        }
    }

    /// `data`, coded as `coding`, which a reader needs no parameters for.
    fn of(coding: ImageCoding, data: Vec<u8>) -> Coded {
        Coded {
            filter: Some(coding.filter()),
            ..Coded::plain(data)
        }
    }

    /// The samples deflated.
    fn flate(samples: &[u8], effort: DeflateLevel) -> Coded {
        Coded::of(
            ImageCoding::Flate,
            tinker_pdf_filters::zlib_compress_at(samples, effort),
        )
    }

    /// The bytes of its streams.
    fn stored(&self) -> usize {
        self.data.len() + self.globals.len()
    }
}

/// What a globals stream costs the file beside its bytes, at the most: its
/// object's number, keywords and dictionary, its entry in the cross-reference
/// table (7.5.4), the `/DecodeParms` that names it, and the vector and padding
/// a cipher adds to a stream (7.6.2).
const GLOBALS_OBJECT: usize = 160;

/// Codes the samples as `target` says, with `effort` where that is Flate.
fn encode(
    editor: &DocumentEditor,
    layout: &Layout,
    samples: &[u8],
    target: Target,
    effort: DeflateLevel,
) -> Result<(ImageCoding, Coded), UntouchedImageReason> {
    let encoder = |e: &dyn core::fmt::Display| UntouchedImageReason::Encoder(e.to_string());
    match target {
        Target::Flate => Ok((ImageCoding::Flate, Coded::flate(samples, effort))),
        Target::Jpeg {
            tables,
            process,
            huffman,
        } => {
            use tinker_pdf_filters::{
                jpeg_encode, JpegOptions, JpegQuantisation, JpegSampling, JpegSource,
                JpegSourceColour,
            };
            let colour = if layout.components == 3 {
                JpegSourceColour::Rgb
            } else {
                JpegSourceColour::Gray
            };
            let sampling = if tables.subsampled && layout.components == 3 {
                JpegSampling::FourTwoZero
            } else {
                JpegSampling::FourFourFour
            };
            let coded = jpeg_encode(
                &JpegSource {
                    width: layout.width,
                    height: layout.height,
                    colour,
                    stride: layout.stride(),
                    data: samples,
                },
                &JpegOptions {
                    quantisation: JpegQuantisation::Tables {
                        luminance: tables.luminance,
                        chrominance: tables.chrominance,
                    },
                    sampling,
                    huffman,
                    process,
                    ..JpegOptions::default()
                },
            )
            .map_err(|e| encoder(&e))?;
            let coding = ImageCoding::Jpeg;
            Ok((coding, Coded::of(coding, coded)))
        }
        Target::CcittG4 => {
            let coded = tinker_pdf_filters::ccitt_g4_encode(&tinker_pdf_filters::CcittSource {
                columns: layout.width,
                rows: layout.height,
                // A one-bit sample of 0 is black in DeviceGray and the
                // painted value of a stencil; Table 11's default reads 0 as
                // black, so the bits go through as they are.
                black_is_1: false,
                stride: layout.stride(),
                end_of_block: true,
                data: samples,
            })
            .map_err(|e| encoder(&e))?;
            let mut parms = Dict::new();
            parms.insert(editor.intern(b"K"), Object::Int(-1));
            parms.insert(
                editor.intern(b"Columns"),
                Object::Int(i64::from(layout.width)),
            );
            parms.insert(
                editor.intern(b"Rows"),
                Object::Int(i64::from(layout.height)),
            );
            let coding = ImageCoding::CcittG4;
            let coded = Coded::of(coding, coded);
            Ok((coding, Coded { parms, ..coded }))
        }
        Target::Jbig2 { symbols } => {
            use tinker_pdf_filters::{jbig2_page, Jbig2PageCoding, Jbig2Raster};
            // T.88 6.2.2 codes 1 for black, and a one-bit sample is 0 for
            // black: the inversion the read side undoes in `jbig2_samples`.
            let inverted: Vec<u8> = samples.iter().map(|b| !b).collect();
            let raster = Jbig2Raster {
                width: layout.width,
                height: layout.height,
                stride: layout.stride(),
                data: &inverted,
            };
            let asked = if symbols {
                Jbig2PageCoding::Symbols {
                    overhead: GLOBALS_OBJECT,
                }
            } else {
                Jbig2PageCoding::Generic
            };
            let page = jbig2_page(&raster, asked).map_err(|e| encoder(&e))?;
            let coding = if page.globals.is_empty() {
                ImageCoding::Jbig2Generic
            } else {
                ImageCoding::Jbig2Symbols
            };
            let coded = Coded::of(coding, page.stream);
            let globals = page.globals;
            Ok((coding, Coded { globals, ..coded }))
        }
    }
}

/// The objects an image was written with, beside its own.
struct Beside {
    soft_mask: Option<ObjRef>,
    globals: Option<ObjRef>,
}

/// Replaces the image's stream, keeping every key that still describes it,
/// and answers what was written beside it: the soft mask `mask` became, and
/// the globals `coded` has.
fn write(
    editor: &mut DocumentEditor,
    found: &Found,
    image: &ImageSamples,
    layout: &Layout,
    coded: Coded,
    mask: Option<Coded>,
) -> Beside {
    // What the new bytes make stale: the coding, its parameters under either
    // name a reader takes them by, the stored length (written for the stream)
    // and the decoded length hint, and the dimensions, which are written again
    // below.
    let mut stale = vec![
        Name::FILTER,
        Name::DECODE_PARMS,
        Name::LENGTH,
        editor.intern(b"DP"),
        editor.intern(b"DL"),
        editor.intern(b"Width"),
        editor.intern(b"Height"),
    ];
    // Table 89: on a JPEG 2000 image `/Decode` says nothing, and
    // `/SMaskInData` is said of no other.
    if image.codec == SampleCodec::Jpx {
        stale.extend([editor.intern(b"Decode"), editor.intern(b"SMaskInData")]);
    }
    let mut dict: Dict = found
        .dict
        .iter()
        .filter(|(key, _)| !stale.contains(key))
        .cloned()
        .collect();
    // An image codec states its own depth and may leave its space to its
    // reader, and a stream says neither.
    if image.codec != SampleCodec::Stream {
        dict.insert(
            editor.intern(b"BitsPerComponent"),
            Object::Int(i64::from(layout.bits)),
        );
        if !image.space_stated && !image.stencil {
            let space: &[u8] = match layout.components {
                1 => b"DeviceGray",
                3 => b"DeviceRGB",
                _ => b"DeviceCMYK",
            };
            dict.insert(Name::COLOR_SPACE, Object::Name(editor.intern(space)));
        }
    }
    let soft_mask = mask.map(|coded| {
        let reference = editor.allocate();
        let mut dict = Dict::new();
        for (key, name) in [
            (Name::TYPE, &b"XObject"[..]),
            (Name::SUBTYPE, b"Image"),
            (Name::COLOR_SPACE, b"DeviceGray"),
        ] {
            dict.insert(key, Object::Name(editor.intern(name)));
        }
        dict.insert(
            editor.intern(b"BitsPerComponent"),
            Object::Int(i64::from(layout.bits)),
        );
        put(editor, reference, dict, layout, coded);
        reference
    });
    if let Some(mask) = soft_mask {
        dict.insert(editor.intern(b"SMask"), Object::Ref(mask));
    }
    let globals = put(editor, found.reference, dict, layout, coded);
    Beside { soft_mask, globals }
}

/// Writes an image's stream: `dict`, the size `layout` says and what reads
/// `coded`. Answers the stream its globals were written as.
fn put(
    editor: &mut DocumentEditor,
    reference: ObjRef,
    mut dict: Dict,
    layout: &Layout,
    coded: Coded,
) -> Option<ObjRef> {
    dict.insert(
        editor.intern(b"Width"),
        Object::Int(i64::from(layout.width)),
    );
    dict.insert(
        editor.intern(b"Height"),
        Object::Int(i64::from(layout.height)),
    );
    if let Some(filter) = coded.filter {
        dict.insert(Name::FILTER, Object::Name(editor.intern(filter)));
    }
    let mut parms = coded.parms;
    let globals = (!coded.globals.is_empty()).then(|| {
        let globals = editor.allocate();
        editor.put_stream(
            globals,
            StreamData {
                dict: Dict::new(),
                data: coded.globals,
            },
        );
        parms.insert(editor.intern(b"JBIG2Globals"), Object::Ref(globals));
        globals
    });
    if !parms.is_empty() {
        dict.insert(Name::DECODE_PARMS, Object::Dict(parms));
    }
    // Every number of it is the image's.
    editor.put_stream_stated(
        reference,
        StreamData {
            dict,
            data: coded.data,
        },
    );
    globals
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gray(width: u32, height: u32) -> Layout {
        Layout {
            width,
            height,
            bits: 8,
            precision: 8,
            components: 1,
            indexed: false,
            colour_key: false,
        }
    }

    /// The factor is the ceiling of the finest placement's ratio, per axis,
    /// with a whole ratio staying whole and the factor never past the image.
    #[test]
    fn the_reduction_is_the_ceiling_at_the_finest_placement() {
        let layout = gray(100, 60);
        let at = |w: f64, h: f64| {
            Axes::of(&Matrix {
                a: w,
                b: 0.0,
                c: 0.0,
                d: h,
                e: 0.0,
                f: 0.0,
            })
        };
        let once = at(72.0, 36.0).expect("a placement");
        // 100 samples over one inch is 100 ppi; 60 over half an inch, 120.
        assert_eq!(reduction(&layout, once, 50.0), (2, 3));
        assert_eq!(reduction(&layout, once, 40.0), (3, 3));
        // Twice as large elsewhere does not matter: the finest placement does,
        // unless it is the largest that is asked for.
        let large = at(144.0, 72.0).expect("a placement");
        let twice = large.with(&once, MeasuredAt::Smallest);
        assert_eq!(reduction(&layout, twice, 40.0), (3, 3));
        let twice = once.with(&large, MeasuredAt::Largest);
        assert_eq!(reduction(&layout, twice, 40.0), (2, 2));
        // Each axis by itself, where neither placement is the finest of both.
        let wide = at(144.0, 18.0).expect("a placement");
        let each = |measured| once.with(&wide, measured);
        assert_eq!(reduction(&layout, each(MeasuredAt::Smallest), 40.0), (3, 6));
        assert_eq!(reduction(&layout, each(MeasuredAt::Largest), 40.0), (2, 3));
        assert_eq!(reduction(&layout, once, 1000.0), (1, 1));
        assert_eq!(reduction(&layout, once, 0.001), (100, 60));
        // A degenerate placement measures nothing; a turned one measures its
        // own axes.
        assert_eq!(at(0.0, 0.0), None);
        let turned = Axes::of(&Matrix {
            a: 0.0,
            b: 72.0,
            c: -36.0,
            d: 0.0,
            e: 0.0,
            f: 0.0,
        })
        .expect("a placement");
        assert_eq!(reduction(&layout, turned, 50.0), (2, 3));
    }

    /// A page whose `/UserUnit` is 2 draws a unit of default user space two
    /// seventy-seconds of an inch long (7.7.3.3): the placement that shows
    /// 100 and 120 samples an inch on a page of unit 1 shows 50 and 60 on
    /// it, and the factor is the paper's.
    #[test]
    fn the_reduction_is_measured_on_the_paper_of_the_pages_unit() {
        let layout = gray(100, 60);
        let placed = Axes::of(&Matrix {
            a: 72.0,
            b: 0.0,
            c: 0.0,
            d: 36.0,
            e: 0.0,
            f: 0.0,
        })
        .expect("a placement");
        assert_eq!(
            placed.on_page(1.0),
            Some(placed),
            "a unit of 1 is as it was"
        );
        assert_eq!(reduction(&layout, placed, 40.0), (3, 3));
        let doubled = placed.on_page(2.0).expect("a placement");
        assert_eq!(reduction(&layout, doubled, 40.0), (2, 2));
        assert_eq!(placed.on_page(f64::INFINITY), None, "no length on no page");
    }

    /// A fitted image has the samples its size holds at the resolution asked
    /// for, whole ones, at least one and never more than it had; and an image
    /// no finer than the threshold on either axis has nothing done to it,
    /// whichever filter is asked.
    #[test]
    fn a_fitted_size_is_the_whole_samples_the_resolution_leaves() {
        let layout = gray(100, 60);
        // An inch by half of one: 100 and 120 to the inch.
        let placed = Axes { x: 72.0, y: 36.0 };
        for (ppi, size) in [
            (50.0, (50, 25)),
            (33.0, (33, 16)),
            (99.9, (99, 49)),
            (110.0, (100, 55)),
            (1000.0, (100, 60)),
            (0.001, (1, 1)),
            (f64::MAX, (100, 60)),
        ] {
            assert_eq!(fitted_size(&layout, placed, ppi), size, "{ppi}");
        }
        // Lengths whose product with the resolution is short of a whole number
        // by its last bit.
        let third = Axes {
            x: 24.0,
            y: 72.0 / 7.0,
        };
        assert_eq!(fitted_size(&layout, third, 63.0), (21, 9));

        let keep = ImageRecoding::new(ContinuousCodec::Keep, BilevelCodec::Keep);
        for (resampling, resize) in [
            (Resampling::Box, Resize::Blocks(2, 3)),
            (
                Resampling::Average,
                Resize::Fitted(50, 25, crate::resample::Filter::Area),
            ),
            (
                Resampling::Bicubic,
                Resize::Fitted(50, 25, crate::resample::Filter::Cubic),
            ),
        ] {
            let asked = keep.clone().with_resampling(resampling);
            let of = |asked: &ImageRecoding, ppi| Resize::of(asked, &layout, placed, ppi);
            assert_eq!(of(&asked, 50.0), Some(resize));
            assert_eq!(of(&asked, 120.0), None, "none is finer");
            for (threshold, still) in [
                (0.0, true),
                (100.0, true),
                (119.0, true),
                (120.0, false),
                (f64::INFINITY, false),
                (f64::NAN, false),
            ] {
                let asked = asked.clone().with_threshold_ppi(threshold);
                let want = still.then_some(resize);
                assert_eq!(of(&asked, 50.0), want, "{resampling:?} past {threshold}");
            }
        }
    }

    /// A document of `objects`, numbered from 3 after a catalog and a page
    /// tree of the pages `kids` names.
    fn document(kids: &[u32], objects: &[&str]) -> crate::Document {
        let refs: String = kids.iter().map(|kid| format!("{kid} 0 R ")).collect();
        let pages = format!("<< /Type /Pages /Kids [{refs}] /Count {} >>", kids.len());
        let fixed = ["<< /Type /Catalog /Pages 2 0 R >>", &pages];
        let mut out = b"%PDF-1.7\n".to_vec();
        let mut rows = String::from("0000000000 65535 f \n");
        let bodies = fixed.iter().chain(objects);
        let count = 1 + fixed.len() + objects.len();
        for (number, body) in (1..).zip(bodies) {
            rows.push_str(&format!("{:010} 00000 n \n", out.len()));
            out.extend(format!("{number} 0 obj\n{body}\nendobj\n").bytes());
        }
        let xref = out.len();
        let end = format!(
            "xref\n0 {count}\n{rows}trailer\n<< /Size {count} /Root 1 0 R >>\n\
             startxref\n{xref}\n%%EOF\n"
        );
        out.extend(end.bytes());
        crate::Document::open(out).expect("the document opens")
    }

    /// A stream of `keys` and `content`.
    fn stream(keys: &str, content: &str) -> String {
        let length = content.len();
        format!("<< {keys} /Length {length} >>\nstream\n{content}\nendstream")
    }

    /// What the 24 by 16 cell of a page's one pattern, which it paints with
    /// through a form it draws under each of `transforms`, measures at `at`,
    /// and how many times the cell was walked to say so.
    fn painted_under(transforms: &[Matrix], at: MeasuredAt) -> (Axes, usize) {
        let page = "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 99 99] /Contents 4 0 R \
                    /Resources << /XObject << /F 5 0 R >> >> >>";
        let content: String = transforms
            .iter()
            .map(|m| format!("q {} {} {} {} 0 0 cm /F Do Q\n", m.a, m.b, m.c, m.d))
            .collect();
        let form = stream(
            "/Subtype /Form /BBox [0 0 9 9] /Resources << /Pattern << /P 6 0 R >> >>",
            "/Pattern cs /P scn 0 0 9 9 re f",
        );
        let cell = stream(
            "/PatternType 1 /PaintType 1 /TilingType 1 /BBox [0 0 24 16] /XStep 24 /YStep 16 \
             /Resources << /XObject << /Im 7 0 R >> >>",
            "24 0 0 16 0 0 cm /Im Do",
        );
        let image = stream("/Subtype /Image /Width 1 /Height 1", "0");
        let document = document(&[3], &[page, &stream("", &content), &form, &cell, &image]);
        let view = document.editor().view().expect("it opens as edited");
        CELL_WALKS.with(std::cell::Cell::take);
        let placements = walk(&view, at, None);
        (placements[&7], CELL_WALKS.with(std::cell::Cell::take))
    }

    /// A cell is walked again only where something is painted with it finer
    /// than before, and at a thousand sizes no more than a few times: the
    /// finest is then told to within a power of two, and never coarser. Where
    /// the largest is asked for it is the other way round.
    #[test]
    fn a_cell_is_walked_once_for_each_way_it_is_painted_finer() {
        let near = |a: f64, b: f64| (a - b).abs() < 1e-6 * b;
        let (smallest, largest) = (MeasuredAt::Smallest, MeasuredAt::Largest);
        let turns: Vec<Matrix> = (0..200)
            .map(|k| {
                let (sin, cos) = (f64::from(k) / 10.0).sin_cos();
                Matrix {
                    a: cos,
                    b: sin,
                    c: -sin,
                    d: cos,
                    e: 0.0,
                    f: 0.0,
                }
            })
            .collect();
        for at in [smallest, largest] {
            let (finest, walks) = painted_under(&turns, at);
            assert!(near(finest.x, 24.0) && near(finest.y, 16.0), "{finest:?}");
            assert_eq!(walks, 1, "a turn makes nothing finer or larger");
        }

        let grows: Vec<Matrix> = (1..200)
            .map(|k| Matrix::scale(f64::from(k), f64::from(k)))
            .collect();
        let (finest, walks) = painted_under(&grows, smallest);
        assert!(near(finest.x, 24.0) && near(finest.y, 16.0), "{finest:?}");
        assert_eq!(walks, 1, "a larger one is no finer");
        let (large, walks) = painted_under(&grows, largest);
        for (told, is) in [(large.x, 24.0 * 199.0), (large.y, 16.0 * 199.0)] {
            assert!(told >= is * (1.0 - 1e-6) && told < is * 2.0, "{told}, {is}");
        }
        assert!(walks <= MAX_CELL_ORIGINS + 8, "{walks} walks");

        let across = [Matrix::scale(0.5, 2.0), Matrix::scale(2.0, 0.5)];
        let (finest, walks) = painted_under(&across, smallest);
        assert!(near(finest.x, 12.0) && near(finest.y, 8.0), "{finest:?}");
        assert_eq!(walks, 2, "each is finer one way");
        let (large, walks) = painted_under(&across, largest);
        assert!(near(large.x, 48.0) && near(large.y, 32.0), "{large:?}");
        assert_eq!(walks, 2, "and larger the other");

        let least = 1.0 / 101.0;
        let shrinks: Vec<Matrix> = (0..=1000)
            .map(|k| {
                let scale = 1.0 / (1.0 + f64::from(k) / 10.0);
                Matrix::scale(scale, scale)
            })
            .collect();
        let (large, walks) = painted_under(&shrinks, largest);
        assert!(near(large.x, 24.0) && near(large.y, 16.0), "{large:?}");
        assert_eq!(walks, 1, "a smaller one is no larger");
        let (finest, walks) = painted_under(&shrinks, smallest);
        for (told, is) in [(finest.x, 24.0 * least), (finest.y, 16.0 * least)] {
            assert!(told <= is * (1.0 + 1e-6) && told > is / 2.0, "{told}, {is}");
        }
        assert!(walks <= MAX_CELL_ORIGINS + 7, "{walks} walks");
    }

    /// One transform is within another where no vector comes out of it longer,
    /// and the least length it gives a unit vector is told as the power of two
    /// below it, the greatest as the one above.
    #[test]
    fn a_stretch_is_told_in_every_direction() {
        let m = |a, b, c, d| Matrix {
            a,
            b,
            c,
            d,
            e: 7.0,
            f: 9.0,
        };
        let within = |a: Matrix, b: Matrix| Stretch::of(&a, 1.0).is_within(&Stretch::of(&b, 1.0));
        let wide = m(2.0, 0.0, 0.0, 1.0);
        assert!(within(wide, wide), "itself");
        assert!(within(wide, m(0.0, 2.0, -1.0, 0.0)), "itself, turned");
        assert!(within(wide, Matrix::scale(2.0, 2.0)));
        assert!(!within(Matrix::scale(2.0, 2.0), wide));
        assert!(!within(wide, m(1.0, 0.0, 0.0, 2.0)), "each longer one way");
        assert!(!within(m(1.0, 0.0, 0.0, 2.0), wide));
        // Longer along neither axis, and along the diagonal between them.
        let skewed = m(1.0, 0.0, 0.9, 0.1);
        assert!(!within(skewed, Matrix::scale(1.0, 1.0)));
        assert!(within(skewed, Matrix::scale(1.5, 1.5)));
        assert!(Stretch::of(&wide, 0.5).is_within(&Stretch::of(&Matrix::IDENTITY, 1.0)));

        assert_eq!(Stretch::least(&Matrix::IDENTITY), 1.0);
        assert_eq!(Stretch::least(&m(0.0, 3.0, 5.9, 0.0)), 2.0);
        assert_eq!(Stretch::least(&Matrix::scale(100.0, 0.3)), 0.25);
        // Singular values of 1.38 and 0.0724.
        assert_eq!(Stretch::least(&skewed), 0.0625);
        assert_eq!(Stretch::least(&m(1.0, 2.0, 2.0, 4.0)), 0.0, "a line");
        assert_eq!(Stretch::least(&m(0.0, 0.0, 0.0, 0.0)), 0.0);

        assert_eq!(Stretch::most(&Matrix::IDENTITY), 1.0);
        assert_eq!(Stretch::most(&m(0.0, 3.0, 5.9, 0.0)), 8.0);
        assert_eq!(Stretch::most(&Matrix::scale(100.0, 0.3)), 128.0);
        assert_eq!(Stretch::most(&skewed), 2.0);
        assert_eq!(Stretch::most(&m(1.0, 2.0, 2.0, 4.0)), 8.0, "five to a line");
        assert_eq!(Stretch::most(&m(0.0, 0.0, 0.0, 0.0)), 0.0);
    }

    /// A stream is run for its images only where one of its operators can
    /// come to draw one, whatever the bytes of its inline images spell.
    #[test]
    fn a_stream_that_draws_no_image_xobject_is_told_by_its_operators() {
        let idle = Idle::default();
        let bitmap = b"1 0 0 0 8 8 d1 q 8 0 0 8 0 0 cm\nBI /W 8 /H 1 /IM true ID (Do) Tj gs\nEI Q";
        for (stream, content, places) in [
            (1, &b"1 0 0 0 1 1 d1 0 0 1 1 re f"[..], false),
            (2, bitmap, false),
            (3, b"/Do Tj_ (gs) pop /Pattern cs 0 1 0 rg", false),
            (4, b"/Im Do", true),
            (5, b"/G gs", true),
            (6, b"/P scn", true),
            (7, b"/P SCN", true),
            (8, b"(a) Tj", true),
            (9, b"[(a)] TJ", true),
            (10, b"(a) '", true),
            (11, b"0 0 (a) \"", true),
            (12, b"BI /W 1 /H 1 /IM true ID 0\nEI /Im Do", true),
        ] {
            assert_eq!(idle.can_place(stream, content), places, "stream {stream}");
        }
        // Told once for a stream.
        assert!(!idle.can_place(1, b"/Im Do"));
    }

    /// A page's images are undone in their order for as long as there is room
    /// for what their samples take over what their codec did, and one there is
    /// no room for stays in its codec. An update has only those undone that the
    /// editor changed, since it writes no other.
    #[test]
    fn images_are_undone_while_there_is_room_for_their_samples() {
        let jpeg = |width: u32, height: u32| {
            let samples: Vec<u8> = (0..width * height).map(|i| (i % 251) as u8).collect();
            let source = tinker_pdf_filters::JpegSource {
                width,
                height,
                colour: tinker_pdf_filters::JpegSourceColour::Gray,
                stride: width as usize,
                data: &samples,
            };
            let options = tinker_pdf_filters::JpegOptions::default();
            let coded = tinker_pdf_filters::jpeg_encode(&source, &options).expect("it is coded");
            let digits = tinker_pdf_filters::ascii_hex_encode(&coded);
            let digits = String::from_utf8(digits).expect("digits");
            let keys = format!(
                "/Subtype /Image /Width {width} /Height {height} /ColorSpace /DeviceGray \
                 /BitsPerComponent 8 /Filter [/ASCIIHexDecode /DCTDecode]"
            );
            (
                stream(&keys, &digits),
                (width * height) as usize - digits.len(),
            )
        };
        let [(large, most), (larger, _), (small, some)] =
            [(200, 100), (200, 120), (120, 80)].map(|(width, height)| jpeg(width, height));
        let page = "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] >>";
        let doc = document(&[3], &[page, &large, &larger, &small]);
        let undone = |editor: &DocumentEditor| -> Vec<u32> {
            let is_plain = |num: &u32| {
                let object = editor.get(ObjRef::new(*num, 0)).expect("an image");
                !object
                    .as_dict()
                    .is_some_and(|dict| dict.contains_key(Name::FILTER))
            };
            (4..=6).filter(is_plain).collect()
        };

        let rewrite = WriteOptions::default();
        for (room, wanted) in [
            (most + some, vec![4, 6]),
            (most + some - 1, vec![4]),
            (most - 1, vec![6]),
            (0, Vec::new()),
            (usize::MAX, vec![4, 5, 6]),
        ] {
            let mut editor = doc.editor();
            let done = undo(&mut editor, &rewrite, room, None, Parallelism::Serial);
            assert_eq!(undone(&editor), wanted, "with {room} bytes of room");
            assert!(done.added <= room, "{} bytes in {room}", done.added);
            let kept = (4..=6).filter(|num| !wanted.contains(num));
            let kept = kept.map(|num| (num, KeptStreamReason::NoRoom));
            assert_eq!(done.kept, kept.collect(), "with {room} bytes of room");
        }

        let update = WriteOptions {
            mode: WriteMode::Incremental,
            ..WriteOptions::default()
        };
        let mut editor = doc.editor();
        let object = editor.get(ObjRef::new(5, 0)).expect("an image");
        let dict = object.as_dict().cloned().expect("its dictionary");
        assert!(editor.put_dict_stated(ObjRef::new(5, 0), dict));
        undo(&mut editor, &update, usize::MAX, None, Parallelism::Serial);
        assert_eq!(undone(&editor), [5]);
    }

    /// 8.6.5.6's keys are found in whatever holds a resource dictionary: an
    /// object of its own, a page's, a form's, one within an array.
    #[test]
    fn a_default_colour_space_is_found_wherever_a_dictionary_names_it() {
        let found = |objects: &[&str]| default_spaces(document(&[], objects).cos());
        assert_eq!(
            found(&["<< /ColorSpace << /Named /DeviceRGB >> >>", "[/DefaultRGB]"]),
            [false; 3],
            "a space of another name, and the name where it names nothing"
        );
        let grey = "<< /DefaultGray [/CalGray << /WhitePoint [0.95 1 1.09] >>] >>";
        assert_eq!(found(&[grey]), [true, false, false]);
        let form = stream(
            "/Subtype /Form /Resources << /ColorSpace << /DefaultRGB 3 0 R >> >>",
            "",
        );
        assert_eq!(found(&["[/CalRGB << >>]", &form]), [false, true, false]);
        assert_eq!(
            found(&["[1 [<< /ColorSpace << /DefaultCMYK 4 0 R >> >>]]", grey]),
            [true, false, true]
        );
    }

    /// 12.5.5: a box mapped onto a rectangle twice its size and elsewhere.
    #[test]
    fn an_appearance_is_fitted_to_its_rectangle() {
        let a = appearance_matrix(
            [100.0, 200.0, 140.0, 220.0],
            [0.0, 0.0, 20.0, 10.0],
            &Matrix::IDENTITY,
        )
        .expect("a matrix");
        assert_eq!(a.apply(0.0, 0.0), (100.0, 200.0));
        assert_eq!(a.apply(20.0, 10.0), (140.0, 220.0));
    }
}
