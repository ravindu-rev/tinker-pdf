//! Image recompression and downsampling on save: [`crate::write::SaveOptions::images`].
//!
//! Off by default, and off means **off**: with [`ImagePolicy::Keep`] this
//! module is never entered and every image stream is written through as the
//! file stored it, byte for byte. A caller who asks names a coding per image
//! kind and, optionally, a resolution, and gets back a report naming every
//! image by object reference — what it carries now, or why it was left as it
//! was (ruling 10).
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
//!   pages, form XObjects at any depth, annotation appearances — and the
//!   interpreter is `tinker-pdf-content`, which `tinker-pdf-cos` does not
//!   depend on (`cargo xtask dag`). A `WriteOptions::images` carrying a
//!   resolution would be a field the crate holding it cannot act on, the
//!   silent-flag shape `write.rs`'s module header rejects for fonts.
//! - **`WriteOptions` describes bytes on disk**, and it promises — in
//!   `crate::ImageData::Compressed`'s contract, on the cos side — that the
//!   writer never re-encodes image bytes. That is a promise worth keeping on
//!   the door that has always kept it; this pass runs *before* that writer,
//!   on the editor, and the writer still re-encodes nothing.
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
//!   [`BilevelCodec`] says:
//!   deflate, ITU-T T.6 (`/CCITTFaxDecode` with `/K -1`), or a T.88 generic
//!   region (`/JBIG2Decode`, an embedded stream of three segments). All three
//!   are lossless, so the samples come back bit for bit, and none is ever
//!   downsampled — a box filter makes grey of black and white, which a
//!   one-bit image cannot hold.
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
//! **Downsampling** ([`ImageRecoding::max_ppi`]) is an integer box filter,
//! one whole factor per axis, chosen so that **no placement of the image is
//! finer than the caller's number on either axis**: a placement whose
//! transform maps the unit square's `x` axis to a vector `L` units of default
//! user space long — `√(a² + b²)`, measured as `Page::images` measures a
//! placement's resolution (`images::placement_axes`) — on a page whose
//! `/UserUnit` is `u` shows `Width` samples over `L · u / 72` inches
//! (7.7.3.3), so the factor is `ceil(finest ppi / max_ppi)`, a resolution on
//! the paper whatever the page's unit. Each output sample is the mean of its
//! block, rounded half up, and a partial block at the right or bottom edge is
//! the mean of the samples it has. Only an eight-bit, non-indexed image is
//! resampled.
//!
//! **The result is kept only if it is smaller** than the stream the file
//! stored, as the font pass keeps a face whose subset came out no smaller.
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
//!   this build does not know, a codec another filter follows, a stream whose
//!   bytes are in another file), a codec's own refusal, or a stencil mask
//!   stored through a codec read for colour.
//! - **Samples that are partly this reader's**: an image codec that gave every
//!   sample and named the damage it stepped over to do it. The picture the
//!   file still holds is left for a reader that makes more of it, and not
//!   written down as whole.
//! - **What only the codec says**: a JPEG 2000 image whose own opacity its
//!   colours are multiplied by, or that stands beside an `/SMask`; one in a
//!   colour its file specifies and no device space is; one of no `/ColorSpace`
//!   in a document that defines a default for the device space it is in
//!   (8.6.5.6), which remaps a space an image names and not one it leaves out;
//!   a JPEG of twelve bits, and a JPEG 2000 image of sixteen in DeviceGray or
//!   DeviceRGB, whose bytes on a page are not the ones a stream's would be;
//!   and a colour-key `/Mask` on either, which a page passes over there and
//!   honours on a stream.
//! - **A colour-key `/Mask`** (8.9.6.4) under a lossy coding or a resample:
//!   which pixels are masked is decided by exact sample equality, and neither
//!   preserves it. A lossless coding does, and is allowed.
//! - **A soft mask with `/Matte`** (11.6.5.3), and its parent, are never
//!   resampled: the matte relation requires the mask and the image to keep
//!   the same dimensions, and the two need not share placements.
//! - **`/Indexed`**: samples are palette indices, which neither a quantiser
//!   nor a mean means anything for.
//! - **Depth or components** a coding cannot carry.
//! - **No placement** a walked content stream draws — an image reached only
//!   through a tiling pattern's cell, a Type 3 glyph or a soft mask's group,
//!   which this pass does not interpret — is recoded but never resampled,
//!   because there is no resolution to measure.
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

use tinker_pdf_content::{interpret, Device, FontSource, Form, GraphicsState, ImageRef, Matrix};
use tinker_pdf_cos::{
    CosDocument, Dict, DocumentEditor, Name, ObjRef, Object, StreamData, XrefEntry,
};
pub use tinker_pdf_filters::{JpegHuffman, JpegPreset, JpegProcess};

use crate::images::{ImageOpacity, ImageSpace, SampleCodec};
use crate::resources::{Operation, PageResources};
use crate::samples::{ImageSamples, SampleRefusal};
use crate::Parallelism;

/// What a save does to the document's images. See [`crate::write::SaveOptions::images`].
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
        }
    }

    /// The same, a JPEG written by `process`.
    #[must_use]
    pub fn with_jpeg_process(mut self, process: JpegProcess) -> ImageRecoding {
        self.jpeg_process = process;
        self
    }

    /// The same, a JPEG coded with `huffman`'s tables.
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
}

/// How a continuous-tone image is coded.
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

/// How a bilevel image is coded. All three are lossless.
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
}

/// The coding an image carries after the pass.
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
}

/// Why an image was left as the file stored it, or kept its resolution.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum UntouchedImageReason {
    /// The policy asks nothing of this kind of image.
    NotAsked,
    /// Stored through a filter that gives no samples: `Crypt`, a name this
    /// build does not know, an image codec another filter follows, or `F` for
    /// a stream whose bytes are in another file (7.3.8.2).
    Filter {
        /// The filter's name, as the file writes it.
        name: String,
    },
    /// The filters failed, or produced fewer bytes than the image's size, its
    /// components and its depth promise — or the dictionary states no positive
    /// 32-bit `/Width`, `/Height` or a depth 8.9.5.1 allows, or for a fax or a
    /// JBIG2 page a side past the 65 536 those are read to. No other size is
    /// refused for being large: what it costs is samples, and those are
    /// bounded where every stream is decoded.
    Undecodable,
    /// The image codec's own decoder refused the stream.
    Codec {
        /// Which.
        codec: SampleCodec,
        /// Its reason.
        why: String,
    },
    /// The image codec's decoder gave every sample and tolerated damage to do
    /// it, so that some of them are its own way past it and not the picture.
    Damaged {
        /// What it tolerated, by the names [`crate::PageImage::warnings`]
        /// gives them.
        warnings: Vec<String>,
    },
    /// A `/ColorSpace` whose component count this pass cannot read.
    UnknownColourSpace,
    /// The `/ColorSpace` has another number of components than the image
    /// codec's samples.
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
    UnstatedSpace,
    /// A JPEG 2000 image that names no `/ColorSpace` and whose own colour
    /// specification (7.4.9) is one no device space is.
    CodestreamColour,
    /// A stencil mask (8.9.6.2) stored as a JPEG or as a JPEG 2000 image, the
    /// codecs read for colour.
    Stencil,
    /// A JPEG 2000 image the page masks by its own opacity (Table 89's
    /// `/SMaskInData`) where no soft mask says the same: its colours are
    /// multiplied by that opacity, it names an `/SMask` as well, or it is
    /// itself another image's mask.
    Opacity,
    /// A colour-key `/Mask` (8.9.6.4), which a lossy coding or a resample
    /// would change the masked pixels of, and any coding of a JPEG or a
    /// JPEG 2000 image, which a page draws with no regard to one.
    ColourKeyMask,
    /// A soft mask carrying `/Matte`, or the image it masks (11.6.5.3): the
    /// two must keep the same dimensions.
    Matte,
    /// `/Indexed`: palette indices, which no quantiser or mean applies to.
    Indexed,
    /// A depth the coding or the resample cannot carry, or no stream says as
    /// its codec did: a JPEG of twelve bits, and a JPEG 2000 image of sixteen
    /// in DeviceGray or DeviceRGB.
    Depth {
        /// Bits a sample has: `/BitsPerComponent`, or the codec's own.
        bits: u8,
    },
    /// A component count the JPEG coding cannot carry (it codes one or three).
    Components {
        /// How many.
        count: u8,
    },
    /// One bit: a box filter would make grey.
    Bilevel,
    /// No walked content stream places it, so there is no resolution to
    /// measure.
    Unplaced,
    /// The new coding was no smaller than the stored one.
    NotSmaller,
    /// The encoder refused, in its own words.
    Encoder(String),
}

impl core::fmt::Display for UntouchedImageReason {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            UntouchedImageReason::NotAsked => f.write_str("the policy asks nothing of it"),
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
            UntouchedImageReason::Bilevel => f.write_str("one bit: a box filter makes grey"),
            UntouchedImageReason::Unplaced => f.write_str("no walked content stream draws it"),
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
    /// And after, those of [`Recoded::soft_mask`] among them.
    pub after: usize,
    /// Downsampling was asked for and not done to this image, and why.
    pub resolution_kept: Option<UntouchedImageReason>,
    /// The `/SMask` image written for the opacity a JPEG 2000 image carried
    /// within its own codestream and was masked by (Table 89's
    /// `/SMaskInData 1`), deflated.
    pub soft_mask: Option<ObjRef>,
}

/// One image written through as the file stored it.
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
/// decodes — the pages' and appearances' content, each form the walk enters,
/// and the samples of each image it recodes. `parallelism` is the threads a
/// JPEG 2000 image is decoded on.
pub(crate) fn apply(
    editor: &mut DocumentEditor,
    recoding: &ImageRecoding,
    work: Option<&Arc<crate::stats::Work>>,
    parallelism: Parallelism,
) -> ImageReport {
    // The editor's own objects resolve in the view, so an image or a page it
    // added is swept and walked like one the file had. A view that will not
    // open is a defect in the writer or the reader rather than in the input;
    // the file as opened is the fallback, and its images are still swept, all
    // but those the editor changed, whose samples that file does not have.
    let view = editor.view();
    let whole = view.is_ok();
    let view = view.unwrap_or_else(|_| editor.shared_document());
    let max_ppi = recoding.max_ppi.filter(|ppi| ppi.is_finite() && *ppi > 0.0);
    let placements = if max_ppi.is_some() {
        walk(&view, work)
    } else {
        BTreeMap::new()
    };

    let images = sweep(editor, &view);
    let masks = mask_targets(editor, &images);
    let pass = Pass {
        recoding,
        max_ppi,
        reader: PageResources::unscoped(&view, Operation::new(work.cloned()).on(parallelism)),
        view,
        defaults: OnceCell::new(),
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
                placed = Some(placed.map_or(*theirs, |ours| ours.finer(theirs)));
            }
        }
        let job = Job {
            image,
            placed,
            is_mask: masks.parents.contains_key(&image.reference.num),
            matte: masks.matte.contains(&image.reference.num),
        };
        let outcome = if whole || !editor.has_changed(image.reference) {
            recode_one(editor, &pass, &job)
        } else {
            Err(UntouchedImageReason::Undecodable)
        };
        match outcome {
            Ok(recoded) => report.recoded.push(recoded),
            Err(reason) => report.untouched.push(UntouchedImage {
                image: image.reference,
                bytes: stored_len(&pass.view, image.reference),
                reason,
            }),
        }
    }
    report
}

// ---------------------------------------------------------------------------
// The sweep.
// ---------------------------------------------------------------------------

/// One image XObject the sweep found.
struct Found {
    reference: ObjRef,
    dict: Dict,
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
fn sweep(editor: &DocumentEditor, view: &CosDocument) -> Vec<Found> {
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
        let is_image = dict
            .get_name(subtype)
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
struct Masks {
    /// Mask object number to the numbers of the images that name it.
    parents: HashMap<u32, Vec<u32>>,
    /// Images on either side of a `/Matte` relation.
    matte: BTreeSet<u32>,
}

fn mask_targets(editor: &DocumentEditor, images: &[Found]) -> Masks {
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

/// The shortest each axis of an image's unit square is drawn, in points,
/// over every placement the walk found: the finest placement on each axis is
/// all a resolution needs, so that is all that is kept.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Shortest {
    x: f64,
    y: f64,
}

impl Shortest {
    /// A placement's two axes, where both are finite and not degenerate:
    /// their lengths in default user space, as `images::placement_axes`
    /// measures every placement — the listing's resolutions take theirs
    /// there too.
    fn of(m: &Matrix) -> Option<Shortest> {
        let (x, y) = crate::images::placement_axes(&[m.a, m.b, m.c, m.d, m.e, m.f]);
        (x > 0.0 && y > 0.0 && x.is_finite() && y.is_finite()).then_some(Shortest { x, y })
    }

    /// The same axes on a page whose unit of default user space is `unit`
    /// seventy-seconds of an inch (7.7.3.3, `/UserUnit`): their lengths in
    /// points of the page as printed, where both still are finite and not
    /// degenerate. A unit of 1 leaves them as they are.
    fn on_page(self, unit: f64) -> Option<Shortest> {
        let (x, y) = (self.x * unit, self.y * unit);
        (x > 0.0 && y > 0.0 && x.is_finite() && y.is_finite()).then_some(Shortest { x, y })
    }

    fn finer(self, other: &Shortest) -> Shortest {
        Shortest {
            x: self.x.min(other.x),
            y: self.y.min(other.y),
        }
    }
}

/// Image object number to its finest placement.
type Placements = BTreeMap<u32, Shortest>;

/// Interprets every page and every annotation appearance, recording each
/// image's placements.
fn walk(view: &Arc<CosDocument>, work: Option<&Arc<crate::stats::Work>>) -> Placements {
    let found: Arc<Mutex<Option<ObjRef>>> = Arc::new(Mutex::new(None));
    let forms: Arc<Mutex<HashMap<u32, Arc<Vec<u8>>>>> = Arc::new(Mutex::new(HashMap::new()));
    let mut device = Placer {
        found: Arc::clone(&found),
        placements: BTreeMap::new(),
        unit: 1.0,
    };
    for page in crate::stats::pages(view, work) {
        // Its content and its annotations' appearances are measured on it.
        device.unit = crate::images::user_unit(view, page.reference);
        let scope = Scope {
            doc: Arc::clone(view),
            resources: page.resources.clone(),
            ancestry: Vec::new(),
            found: Arc::clone(&found),
            forms: Arc::clone(&forms),
            work: work.cloned(),
        };
        let content = crate::stats::content(view, &page, work);
        interpret(&content, Matrix::IDENTITY, &mut device, &scope);

        for (content, resources, matrix) in appearances(view, page.reference, work) {
            let scope = Scope {
                doc: Arc::clone(view),
                resources,
                ancestry: Vec::new(),
                found: Arc::clone(&found),
                forms: Arc::clone(&forms),
                work: work.cloned(),
            };
            interpret(&content, matrix, &mut device, &scope);
        }
    }
    device.placements
}

/// The device: an image's placement is the CTM at its `Do`.
struct Placer {
    /// The image the scope resolved for the `Do` being drawn.
    found: Arc<Mutex<Option<ObjRef>>>,
    placements: Placements,
    /// The `/UserUnit` of the page being walked.
    unit: f64,
}

impl Device for Placer {
    fn draw_image(&mut self, image: &ImageRef, state: &GraphicsState) {
        if image.inline {
            return;
        }
        let Some(reference) = self.found.lock().ok().and_then(|mut slot| slot.take()) else {
            return;
        };
        // A placement that draws nothing measures nothing.
        let Some(axes) = Shortest::of(&state.ctm).and_then(|axes| axes.on_page(self.unit)) else {
            return;
        };
        self.placements
            .entry(reference.num)
            .and_modify(|seen| *seen = seen.finer(&axes))
            .or_insert(axes);
    }
}

/// A resource scope of the walk.
///
/// Its own `FontSource` rather than [`crate::resources::PageResources`],
/// because the one question the walk asks is "which object did this `Do`
/// name", and the interpreter asks the scope [`FontSource::form`] for every
/// `Do` before it draws an image — so the scope that resolves the name is the
/// one that knows the answer, in the scope the name means something in. It
/// interprets nothing else: no fonts (a glyph draws no image), no Type 3
/// procedures and no soft-mask groups (an image only they reach is
/// [`UntouchedImageReason::Unplaced`]).
struct Scope {
    doc: Arc<CosDocument>,
    resources: Option<Dict>,
    /// The forms this scope is inside, so a form that draws itself is not
    /// entered again (the interpreter's depth cap would stop it, after
    /// sixteen copies).
    ancestry: Vec<u32>,
    found: Arc<Mutex<Option<ObjRef>>>,
    /// Decoded form content, once per form however often it is drawn.
    forms: Arc<Mutex<HashMap<u32, Arc<Vec<u8>>>>>,
    /// The save door's tally, when it is counting: a form's decode counts
    /// into it.
    work: Option<Arc<crate::stats::Work>>,
}

impl Scope {
    fn xobject(&self, name: &[u8]) -> Option<(ObjRef, Dict)> {
        let resources = self.resources.as_ref()?;
        let table = self.doc.resolve_key(resources, self.doc.intern(b"XObject"));
        let reference = table.as_dict()?.get_ref(self.doc.intern(name))?;
        let object = self.doc.get(reference).ok()?;
        Some((reference, object.as_dict()?.clone()))
    }

    fn subtype(&self, dict: &Dict) -> Option<Arc<[u8]>> {
        self.doc
            .resolve_key(dict, self.doc.intern(b"Subtype"))
            .as_name()
            .and_then(|n| self.doc.name_bytes(n))
    }
}

impl FontSource for Scope {
    fn decode(&self, _font: &[u8], _bytes: &[u8]) -> Vec<(u32, String, f64)> {
        Vec::new()
    }

    fn vertical_metrics(&self, _font: &[u8], _code: u32) -> (f64, f64, f64) {
        (0.0, 0.0, 0.0)
    }

    fn form(&self, name: &[u8]) -> Option<Form> {
        if let Ok(mut slot) = self.found.lock() {
            *slot = None;
        }
        let (reference, dict) = self.xobject(name)?;
        match self.subtype(&dict).as_deref() {
            Some(b"Image") => {
                if let Ok(mut slot) = self.found.lock() {
                    *slot = Some(reference);
                }
                None
            }
            Some(b"Form") if !self.ancestry.contains(&reference.num) => {
                let content = {
                    let cached = self
                        .forms
                        .lock()
                        .ok()
                        .and_then(|cache| cache.get(&reference.num).cloned());
                    match cached {
                        Some(content) => content,
                        None => {
                            let content = Arc::new(
                                crate::stats::decoded(&self.doc, reference, self.work.as_ref())
                                    .ok()?,
                            );
                            if let Ok(mut cache) = self.forms.lock() {
                                cache.insert(reference.num, Arc::clone(&content));
                            }
                            content
                        }
                    }
                };
                Some(Form {
                    content: content.as_ref().clone(),
                    matrix: matrix_of(&self.doc, &dict, b"Matrix").unwrap_or(Matrix::IDENTITY),
                    bbox: None,
                    group: None,
                    stream: (u64::from(reference.num) << 16) | u64::from(reference.gen),
                })
            }
            _ => None,
        }
    }

    fn form_scope(&self, name: &[u8]) -> Option<Arc<Self>> {
        let (reference, dict) = self.xobject(name)?;
        // Always a scope of its own, even for a form with no `/Resources`
        // (which keeps the invoking one, 8.10.1), so the ancestry grows with
        // every form entered and a cycle is seen whatever the form brought.
        let own = self
            .doc
            .resolve_key(&dict, Name::RESOURCES)
            .as_dict()
            .cloned();
        let mut ancestry = self.ancestry.clone();
        ancestry.push(reference.num);
        Some(Arc::new(Scope {
            doc: Arc::clone(&self.doc),
            resources: own.or_else(|| self.resources.clone()),
            ancestry,
            found: Arc::clone(&self.found),
            forms: Arc::clone(&self.forms),
            work: self.work.clone(),
        }))
    }
}

/// A six-number matrix under `key`.
fn matrix_of(doc: &CosDocument, dict: &Dict, key: &[u8]) -> Option<Matrix> {
    let value = doc.resolve_key(dict, doc.intern(key));
    let values = value.as_array()?;
    let n = |i: usize| values.get(i).and_then(|v| doc.resolve(v).as_number());
    let m = Matrix {
        a: n(0)?,
        b: n(1)?,
        c: n(2)?,
        d: n(3)?,
        e: n(4)?,
        f: n(5)?,
    };
    m.is_finite().then_some(m)
}

/// A four-number rectangle under `key`, normalised.
fn rect_of(doc: &CosDocument, dict: &Dict, key: &[u8]) -> Option<[f64; 4]> {
    let value = doc.resolve_key(dict, doc.intern(key));
    let values = value.as_array()?;
    let n = |i: usize| values.get(i).and_then(|v| doc.resolve(v).as_number());
    let (x0, y0, x1, y1) = (n(0)?, n(1)?, n(2)?, n(3)?);
    let rect = [x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)];
    rect.iter().all(|v| v.is_finite()).then_some(rect)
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
        let normal = ap.get(view.intern(b"N")).cloned();
        let mut streams = Vec::new();
        match normal {
            Some(Object::Ref(r)) => match view.get(r).ok().as_deref() {
                // A stream is one appearance; a dictionary is one per state.
                Some(Object::Stream(_)) => streams.push(r),
                Some(Object::Dict(states)) => {
                    streams.extend(states.iter().filter_map(|(_, v)| v.as_objref()));
                }
                _ => {}
            },
            Some(Object::Dict(states)) => {
                streams.extend(states.iter().filter_map(|(_, v)| v.as_objref()));
            }
            _ => {}
        }
        for stream in streams {
            let Ok(object) = view.get(stream) else {
                continue;
            };
            let Some(dict) = object.as_dict() else {
                continue;
            };
            let Ok(content) = crate::stats::decoded(view, stream, work) else {
                continue;
            };
            let matrix = matrix_of(view, dict, b"Matrix").unwrap_or(Matrix::IDENTITY);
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
    /// The resolution asked for, where one that can be given was.
    max_ppi: Option<f64>,
    /// The document as the editor has it.
    view: Arc<CosDocument>,
    /// The reader of every image, one operation's, so that a profile or a
    /// globals stream two images share is decoded once.
    reader: PageResources,
    /// Which device spaces a dictionary of the document defines a default
    /// for ([`default_spaces`]), looked for at the first image that names no
    /// space of its own.
    defaults: OnceCell<[bool; 3]>,
}

impl Pass<'_> {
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
    placed: Option<Shortest>,
    is_mask: bool,
    matte: bool,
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
    /// The whole factor per axis its samples are averaged by.
    factors: (u32, u32),
    /// Why the resolution asked for was not given to it.
    resolution_kept: Option<UntouchedImageReason>,
}

/// What the recoding does to an image whose samples are as `layout` says, or
/// why it does nothing.
fn plan(pass: &Pass<'_>, job: &Job<'_>, layout: &Layout) -> Result<Plan, UntouchedImageReason> {
    // The resolution: a factor per axis, or why there is none.
    let mut resolution_kept = None;
    let mut factors = (1u32, 1u32);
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
            (None, Some(placed)) => factors = reduction(layout, placed, max_ppi),
        }
    }
    let resampled = factors != (1, 1);

    // The coding.
    let target = if layout.bilevel() {
        match pass.recoding.bilevel {
            BilevelCodec::Keep => None,
            BilevelCodec::Flate => Some(Target::Flate),
            BilevelCodec::CcittG4 => Some(Target::CcittG4),
            BilevelCodec::Jbig2Generic => Some(Target::Jbig2),
        }
    } else {
        match pass.recoding.continuous {
            ContinuousCodec::Keep => resampled.then_some(Target::Flate),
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
            factors,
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
    pass: &Pass<'_>,
    image: &ImageSamples,
    layout: &Layout,
) -> Result<(), UntouchedImageReason> {
    let device = matches!(
        image.color_space,
        None | Some(ImageSpace::DeviceGray | ImageSpace::DeviceRgb)
    );
    match image.codec {
        // A page passes over a colour key on an image of a codec's own frame,
        // and honours it on a stream.
        SampleCodec::Dct | SampleCodec::Jpx if layout.colour_key => {
            return Err(UntouchedImageReason::ColourKeyMask);
        }
        // 8.9.5.1 has no depth of twelve bits.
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
    if !image.space_stated && !image.stencil && pass.remaps(layout.components) {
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

/// The samples as they are coded: averaged by `factors`, or as they are where
/// there is nothing to average.
fn reduced<'a>(layout: &Layout, samples: &'a [u8], factors: (u32, u32)) -> (Layout, Cow<'a, [u8]>) {
    if factors == (1, 1) {
        return (Layout { ..*layout }, Cow::Borrowed(samples));
    }
    let (width, height, samples) = box_filter(layout, samples, factors);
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
    let colour_key = matches!(
        resolve(
            editor,
            job.image
                .dict
                .get(editor.intern(b"Mask"))
                .unwrap_or(&Object::Null)
        ),
        Object::Array(_)
    );
    // What the dictionary and a codec's own header say of an image is enough
    // to tell one there is nothing to do with, and none is decoded to tell it.
    let image = pass.reader.image_samples_if(reference, |frame| {
        let layout = Layout::of(frame, colour_key);
        plan(pass, job, &layout)?;
        held_by_its_codec(pass, frame, &layout)
    })?;
    let layout = Layout::of(&image, colour_key);
    let Plan {
        target,
        factors,
        resolution_kept,
    } = plan(pass, job, &layout)?;
    held_by_its_codec(pass, &image, &layout)?;
    if image.codec != SampleCodec::Stream && !image.warnings.is_empty() {
        return Err(UntouchedImageReason::Damaged {
            warnings: image.warnings,
        });
    }
    let opacity = own_opacity(editor, job, &image)?;

    let (resized, samples) = reduced(&layout, &image.samples, factors);
    let coded = encode(editor, &resized, &samples, target)?;
    // Coverage, coded losslessly beside whatever the picture is coded as.
    let mask = match opacity {
        Some(opacity) => {
            let (layout, samples) = reduced(&layout.of_opacity(), &opacity.samples, factors);
            Some(encode(editor, &layout, &samples, Target::Flate)?)
        }
        None => None,
    };
    let before = stored_len(&pass.view, reference);
    let after = coded.data.len() + mask.as_ref().map_or(0, |mask| mask.data.len());
    if after >= before {
        return Err(UntouchedImageReason::NotSmaller);
    }
    let soft_mask = write(editor, job.image, &image, &resized, coded, mask);
    Ok(Recoded {
        image: reference,
        coding: target.coding(),
        size: (layout.width, layout.height),
        resized: (resized.width, resized.height),
        before,
        after,
        resolution_kept,
        soft_mask,
    })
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
    Jbig2,
}

impl Target {
    fn coding(self) -> ImageCoding {
        match self {
            Target::Flate => ImageCoding::Flate,
            Target::Jpeg { .. } => ImageCoding::Jpeg,
            Target::CcittG4 => ImageCoding::CcittG4,
            Target::Jbig2 => ImageCoding::Jbig2Generic,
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

/// The whole factor per axis that leaves no placement finer than `max_ppi`.
fn reduction(layout: &Layout, placed: Shortest, max_ppi: f64) -> (u32, u32) {
    // A point is 1/72 inch (8.3.2.3) — a unit of default user space, scaled
    // by the page's `/UserUnit` (7.7.3.3) before it reaches here — so an
    // axis drawn `length` points long shows its samples over `length / 72`
    // inches.
    let finest_x = 72.0 * f64::from(layout.width) / placed.x;
    let finest_y = 72.0 * f64::from(layout.height) / placed.y;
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
    (
        factor(finest_x, layout.width),
        factor(finest_y, layout.height),
    )
}

/// An integer box filter over eight-bit interleaved samples: each output
/// sample is its block's mean, rounded half up, and a partial block at the
/// right or bottom edge is the mean of what it holds.
fn box_filter(layout: &Layout, samples: &[u8], (fx, fy): (u32, u32)) -> (u32, u32, Vec<u8>) {
    let n = usize::from(layout.components);
    let (w, h) = (layout.width as usize, layout.height as usize);
    let (fx, fy) = (fx.max(1) as usize, fy.max(1) as usize);
    let (ow, oh) = (w.div_ceil(fx), h.div_ceil(fy));
    let mut out = Vec::with_capacity(ow * oh * n);
    for oy in 0..oh {
        let rows = oy * fy..((oy + 1) * fy).min(h);
        for ox in 0..ow {
            let cols = ox * fx..((ox + 1) * fx).min(w);
            let count = (rows.len() * cols.len()) as u64;
            for c in 0..n {
                let mut sum = 0u64;
                for y in rows.clone() {
                    for x in cols.clone() {
                        sum += u64::from(samples.get((y * w + x) * n + c).copied().unwrap_or(0));
                    }
                }
                // `count` is at least one: every block holds its first sample.
                out.push(((sum + count / 2) / count.max(1)) as u8);
            }
        }
    }
    (ow as u32, oh as u32, out)
}

/// An image's new stream: the bytes, the `/Filter` and the `/DecodeParms`.
struct Coded {
    data: Vec<u8>,
    filter: &'static [u8],
    parms: Option<Dict>,
}

/// Codes the samples as `target` says.
fn encode(
    editor: &DocumentEditor,
    layout: &Layout,
    samples: &[u8],
    target: Target,
) -> Result<Coded, UntouchedImageReason> {
    let encoder = |e: &dyn core::fmt::Display| UntouchedImageReason::Encoder(e.to_string());
    match target {
        Target::Flate => Ok(Coded {
            data: tinker_pdf_filters::zlib_compress(samples),
            filter: b"FlateDecode",
            parms: None,
        }),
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
            Ok(Coded {
                data: coded,
                filter: b"DCTDecode",
                parms: None,
            })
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
            Ok(Coded {
                data: coded,
                filter: b"CCITTFaxDecode",
                parms: Some(parms),
            })
        }
        Target::Jbig2 => {
            // T.88 6.2.2 codes 1 for black, and a one-bit sample is 0 for
            // black: the inversion the read side undoes in `jbig2_samples`.
            let inverted: Vec<u8> = samples.iter().map(|b| !b).collect();
            let region = tinker_pdf_filters::jbig2_generic_region_segment(
                &tinker_pdf_filters::Jbig2GenericSource {
                    width: layout.width,
                    height: layout.height,
                    template: 0,
                    tpgdon: true,
                    // 6.2.5.3's nominal positions for template 0.
                    at: [(3, -1), (-3, -1), (2, -2), (-2, -2)],
                    stride: layout.stride(),
                    data: &inverted,
                },
                0,
                0,
                0,
            )
            .map_err(|e| encoder(&e))?;
            Ok(Coded {
                data: embedded_jbig2(layout.width, layout.height, &region),
                filter: b"JBIG2Decode",
                parms: None,
            })
        }
    }
}

/// T.88 Annex D.3's embedded organisation, which is what `/JBIG2Decode` reads
/// (7.4.7): a page information segment, one immediate lossless generic region
/// and an end of page, all on page 1, with no file header.
fn embedded_jbig2(width: u32, height: u32, region: &[u8]) -> Vec<u8> {
    // 7.2's header, short form: number, flags (the type in the low six bits),
    // one byte of referred-to count and retention, a one-byte page
    // association, and the data length.
    let segment = |number: u32, kind: u8, data: &[u8]| -> Vec<u8> {
        let mut out = Vec::with_capacity(data.len() + 11);
        out.extend_from_slice(&number.to_be_bytes());
        out.push(kind & 0x3F);
        out.push(0);
        out.push(1);
        out.extend_from_slice(&u32::try_from(data.len()).unwrap_or(u32::MAX).to_be_bytes());
        out.extend_from_slice(data);
        out
    };
    // 7.4.8: width, height, two unknown resolutions, flags (bit 0: the page
    // is eventually lossless; default pixel 0, white) and no striping.
    let mut page = Vec::with_capacity(19);
    page.extend_from_slice(&width.to_be_bytes());
    page.extend_from_slice(&height.to_be_bytes());
    page.extend_from_slice(&0u32.to_be_bytes());
    page.extend_from_slice(&0u32.to_be_bytes());
    page.push(0x01);
    page.extend_from_slice(&0u16.to_be_bytes());
    let mut out = segment(0, 48, &page);
    // 7.3: type 39, the immediate *lossless* generic region — it is.
    out.extend_from_slice(&segment(1, 39, region));
    out.extend_from_slice(&segment(2, 49, &[]));
    out
}

/// Replaces the image's stream, keeping every key that still describes it,
/// and answers the soft mask `mask` was written as.
fn write(
    editor: &mut DocumentEditor,
    found: &Found,
    image: &ImageSamples,
    layout: &Layout,
    coded: Coded,
    mask: Option<Coded>,
) -> Option<ObjRef> {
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
    put(editor, found.reference, dict, layout, coded);
    soft_mask
}

/// Writes an image's stream: `dict`, the size `layout` says and the filter
/// that reads `coded`.
fn put(
    editor: &mut DocumentEditor,
    reference: ObjRef,
    mut dict: Dict,
    layout: &Layout,
    coded: Coded,
) {
    dict.insert(
        editor.intern(b"Width"),
        Object::Int(i64::from(layout.width)),
    );
    dict.insert(
        editor.intern(b"Height"),
        Object::Int(i64::from(layout.height)),
    );
    dict.insert(Name::FILTER, Object::Name(editor.intern(coded.filter)));
    if let Some(parms) = coded.parms {
        dict.insert(Name::DECODE_PARMS, Object::Dict(parms));
    }
    editor.put_stream(
        reference,
        StreamData {
            dict,
            data: coded.data,
        },
    );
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

    /// The box filter, by hand: a 5 x 3 grey image at 2 x 2 is 3 x 2, its
    /// right column and bottom row the means of the partial blocks.
    #[test]
    fn a_box_filter_is_its_blocks_means_rounded_half_up() {
        #[rustfmt::skip]
        let samples = [
            0, 1, 2, 3, 250,
            4, 5, 6, 8, 251,
            9, 10, 11, 12, 13,
        ];
        let (w, h, out) = box_filter(&gray(5, 3), &samples, (2, 2));
        assert_eq!((w, h), (3, 2));
        // (0+1+4+5)/4 = 2.5 -> 3; (2+3+6+8)/4 = 4.75 -> 5;
        // (250+251)/2 = 250.5 -> 251; (9+10)/2 = 9.5 -> 10;
        // (11+12)/2 = 11.5 -> 12; 13.
        assert_eq!(out, vec![3, 5, 251, 10, 12, 13]);
    }

    /// The factor is the ceiling of the finest placement's ratio, per axis,
    /// with a whole ratio staying whole and the factor never past the image.
    #[test]
    fn the_reduction_is_the_ceiling_at_the_finest_placement() {
        let layout = gray(100, 60);
        let at = |w: f64, h: f64| {
            Shortest::of(&Matrix {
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
        // Twice as large elsewhere does not matter: the finest placement does.
        let twice = at(144.0, 72.0).expect("a placement").finer(&once);
        assert_eq!(reduction(&layout, twice, 40.0), (3, 3));
        assert_eq!(reduction(&layout, once, 1000.0), (1, 1));
        assert_eq!(reduction(&layout, once, 0.001), (100, 60));
        // A degenerate placement measures nothing; a turned one measures its
        // own axes.
        assert_eq!(at(0.0, 0.0), None);
        let turned = Shortest::of(&Matrix {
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
        let placed = Shortest::of(&Matrix {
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

    /// A document of `objects`, numbered from 3 after a catalog and an empty
    /// page tree.
    fn document(objects: &[&str]) -> crate::Document {
        let fixed = [
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [] /Count 0 >>",
        ];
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

    /// 8.6.5.6's keys are found in whatever holds a resource dictionary: an
    /// object of its own, a page's, a form's, one within an array.
    #[test]
    fn a_default_colour_space_is_found_wherever_a_dictionary_names_it() {
        let found = |objects: &[&str]| default_spaces(document(objects).cos());
        assert_eq!(
            found(&["<< /ColorSpace << /Named /DeviceRGB >> >>", "[/DefaultRGB]"]),
            [false; 3],
            "a space of another name, and the name where it names nothing"
        );
        let grey = "<< /DefaultGray [/CalGray << /WhitePoint [0.95 1 1.09] >>] >>";
        assert_eq!(found(&[grey]), [true, false, false]);
        let form = "<< /Subtype /Form /BBox [0 0 1 1] /Length 0 /Resources \
                    << /ColorSpace << /DefaultRGB 3 0 R >> >> >>\nstream\n\nendstream";
        assert_eq!(found(&["[/CalRGB << >>]", form]), [false, true, false]);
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
