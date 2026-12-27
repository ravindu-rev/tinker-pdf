//! One image XObject's samples in the image's own colour space, for a writer:
//! [`Document::image_samples`].
//!
//! Feature documentation: `docs/features/content-and-text.md`.
//!
//! # Why not a [`crate::PageImage`]
//!
//! [`crate::Page::images`] says what a page draws. It walks the content, lists
//! an image that will not decode beside one that will, and reports what an
//! image states whether or not its samples bear it out. A writer that codes an
//! image again, or changes its colours, needs less and is owed more: one
//! object's samples, whole, with the space each value is in — and where there
//! is any part of that it would have to guess, a refusal it can act on rather
//! than a picture to be read closely.
//!
//! # One decode
//!
//! The samples come from the functions the renderer's decode calls
//! (`resources.rs`: `stream_samples`' readers, `jpeg_samples`,
//! `jpx_samples`), so a filter chain, a fax's polarity, a JBIG2 page's
//! inversion and a JPEG's colour transform are each read in one place, and
//! what is coded again draws what was drawn. Nothing after them is done:
//! `/Decode` is stated and not applied, no colour is converted, and no mask is
//! read.
//!
//! # What a refusal means
//!
//! [`SampleRefusal`] is this reader's `no`, by reason. It is stricter than a
//! render, which draws the best page it can out of what it was given
//! (ruling 2): an image short of its samples is drawn short and is refused
//! here, since a writer that coded it again would write down as the picture
//! what was only this reader's way past the damage. What a decoder tolerated
//! and still gave every sample for is not refused, and is named beside them
//! ([`ImageSamples::warnings`]), so that a writer decides for itself.

use tinker_pdf_cos::ObjRef;

use crate::images::{ImageOpacity, ImageSpace, SampleCodec};
use crate::resources::{Operation, PageResources};
use crate::Document;

/// An image XObject's samples as its codec coded them, in the image's own
/// colour space ([`Document::image_samples`]).
///
/// A picture of a document as it is kept there, and what is needed to read it:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder, ImageData};
/// use tinker_pdf::{ImageSamples, ImageSpace};
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_image(b"Im", &ImageData::Gray8 { width: 2, height: 2, data: &[0, 90, 180, 255] });
/// # builder.add_page(200.0, 100.0, |page| page.image(b"Im", 20.0, 20.0, 60.0, 60.0));
/// # let document = Document::open(builder.finish())?;
/// let image = document.page(0).ok_or("no page")?.images().remove(0);
/// let image = image.reference.ok_or("it is in the page itself")?;
/// let samples: ImageSamples = document.image_samples(image)?;
/// assert_eq!((samples.width, samples.bits_per_component), (2, 8));
/// assert_eq!(samples.color_space, Some(ImageSpace::DeviceGray));
/// assert_eq!(samples.samples, [0, 90, 180, 255]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct ImageSamples {
    /// Samples across: a JPEG's and a JPEG 2000 image's own frame's, and the
    /// dictionary's `/Width` for every other.
    pub width: u32,
    /// Rows, by the same rule.
    pub height: u32,
    /// Values a pixel.
    pub components: u8,
    /// Bits each value takes in `samples`: 1, 2, 4, 8 or 16. The codec's own,
    /// where a codec coded them, whatever `/BitsPerComponent` claims.
    pub bits_per_component: u8,
    /// Bits of precision a value has: the largest is `2^precision − 1`. It is
    /// `bits_per_component` but where a value is kept as it was coded in more
    /// bits than it needs: a JPEG's of twelve bits in sixteen, or of any between
    /// eight and sixteen where it is lossless, and a JPEG 2000 image's indices of
    /// a few bits in eight.
    pub precision: u8,
    /// The values as 8.9.3 lays them out: rows from the top, each padded to a
    /// byte, a pixel's components together, sixteen-bit values high byte
    /// first. Exactly the rows the geometry asks for.
    pub samples: Vec<u8>,
    /// The space each pixel's values are in, or `None` for a stencil mask,
    /// whose bits are where to paint and no colour (8.9.6.2).
    pub color_space: Option<ImageSpace>,
    /// Whether the dictionary's `/ColorSpace` states that space. Where it
    /// states none, a codec's samples are in the device space of their own
    /// count, and what is written in their place has to say so.
    pub space_stated: bool,
    /// `/Decode` in pairs, as it applies to the samples and not applied
    /// (8.9.5.2): empty where the dictionary writes none, and for a JPEG 2000
    /// image, which no `/Decode` applies to (8.9.5.4).
    pub decode: Vec<(f64, f64)>,
    /// Whether this is a stencil mask, `/ImageMask true`.
    pub stencil: bool,
    /// Which decoder produced the samples.
    pub codec: SampleCodec,
    /// A JPEG 2000 image's own opacity channel, at the samples' depth, where
    /// it carries one, whatever `/SMaskInData` says of it.
    pub opacity: Option<ImageOpacity>,
    /// What the decoder tolerated on the way, each once, by the names
    /// [`crate::PageImage::warnings`] gives them: empty for a stream that was
    /// whole.
    pub warnings: Vec<String>,
}

/// Why [`Document::image_samples`] hands back no samples.
///
/// What there is to say of an object that is asked for as a picture and is none:
///
/// ```
/// # use tinker_pdf::{Document, DocumentBuilder};
/// use tinker_pdf::SampleRefusal;
///
/// # let mut builder = DocumentBuilder::new();
/// # builder.add_page(200.0, 100.0, |page| page.raw(b"0 0 9 9 re f"));
/// # let document = Document::open(builder.finish())?;
/// let catalog = document.cos().trailer().get_ref(tinker_pdf::Name::ROOT).ok_or("it has none")?;
/// assert_eq!(document.image_samples(catalog).err(), Some(SampleRefusal::NotAnImage));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SampleRefusal {
    /// The reference reaches no stream of `/Subtype /Image`.
    ///
    /// Remedy: name an image that the document has: `Page::images` lists those
    /// of a page.
    NotAnImage,
    /// The dictionary states no positive 32-bit `/Width` and `/Height`, none
    /// of the five depths 8.9.5.1 allows for an image no codec coded, or a
    /// side past the 65 536 a fax and a JBIG2 image are read to; or, for a
    /// page's thumbnail, more pixels than a page is rendered in.
    ///
    /// Remedy: have the program that made the document write the image again.
    Geometry,
    /// The stream's bytes are in another file (7.3.8.2), which a save takes in
    /// where it is asked to ([`crate::write::SaveOptions::external`]).
    ///
    /// Remedy: write the stream into the document first, with
    /// `DocumentEditor::internalise_stream`.
    External,
    /// The stream goes through a filter that gives no samples here: `Crypt`,
    /// a name this build does not know, an image codec another filter
    /// follows, or one past the most that are read of a stream's.
    ///
    /// Remedy: have the program that made the document write the image with one
    /// filter that is read.
    Filter {
        /// The filter's name, as the file writes it, or the first 127 bytes of
        /// a longer one.
        name: String,
    },
    /// The image codec's own decoder refused the stream.
    ///
    /// Remedy: get a whole copy of the file, or have the image written again.
    Codec {
        /// Which.
        codec: SampleCodec,
        /// Its reason.
        why: String,
    },
    /// The filters failed, or gave fewer samples than the geometry asks for.
    ///
    /// Remedy: get a whole copy of the file: this image is cut short.
    Samples,
    /// No colour space the samples can be read in: a `/ColorSpace` whose
    /// components cannot be counted, or none at all where the samples do not
    /// say what they are.
    ///
    /// Remedy: have the program that made the document write the image's colour
    /// space again.
    ColorSpace,
    /// The `/ColorSpace` has another number of components than the codec's
    /// samples.
    ///
    /// Remedy: have the program that made the document write the image's colour
    /// space again.
    Components {
        /// The space's.
        space: u8,
        /// The samples'.
        samples: u8,
    },
    /// A stencil mask (8.9.6.2) stored as a JPEG, which has no one bit a
    /// pixel, or as a JPEG 2000 image, which is read for its colour alone.
    ///
    /// Remedy: have the program that made the document write the mask with 1
    /// bit a pixel.
    Stencil,
    /// A JPEG 2000 image with no `/ColorSpace` over it, whose own colour
    /// specification (7.4.9) is one no device space is.
    ///
    /// Remedy: have the program that made the document name the image's colour
    /// space.
    CodestreamColour,
}

impl core::fmt::Display for SampleRefusal {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            SampleRefusal::NotAnImage => f.write_str("the object is no image XObject"),
            SampleRefusal::Geometry => {
                f.write_str("its dictionary states no size or depth its samples can have")
            }
            SampleRefusal::External => f.write_str("its samples are in another file"),
            SampleRefusal::Filter { name } => {
                write!(f, "stored through /{name}, which gives no samples here")
            }
            SampleRefusal::Codec { codec, why } => {
                write!(f, "the {codec:?} decoder refused: {why}")
            }
            SampleRefusal::Samples => f.write_str("its samples would not decode"),
            SampleRefusal::ColorSpace => {
                f.write_str("its colour space's components cannot be counted")
            }
            SampleRefusal::Components { space, samples } => write!(
                f,
                "its colour space has {space} components and its samples {samples}"
            ),
            SampleRefusal::Stencil => {
                f.write_str("a stencil mask stored through a codec read for colour")
            }
            SampleRefusal::CodestreamColour => {
                f.write_str("its codestream's own colour is no device space")
            }
        }
    }
}

impl std::error::Error for SampleRefusal {}

impl Document {
    /// The samples of the image XObject `image` in the image's own colour
    /// space, whichever codec coded them: before `/Decode`, before any colour
    /// conversion and with no mask read, at the precision they were coded in.
    ///
    /// # Errors
    ///
    /// [`SampleRefusal`], by reason, for an image whose samples, space or
    /// geometry a writer would have to guess at.
    ///
    /// How many of a document's pictures could be kept in fewer bits, since they have few colours:
    ///
    /// ```
    /// # use std::collections::BTreeSet;
    /// # use tinker_pdf::{Document, DocumentBuilder, ImageData};
    /// # let mut builder = DocumentBuilder::new();
    /// # builder
    /// #     .add_image(b"Im", &ImageData::Gray8 { width: 4, height: 1, data: &[0, 255, 0, 255] });
    /// # builder.add_page(200.0, 100.0, |page| page.image(b"Im", 20.0, 20.0, 60.0, 60.0));
    /// # let document = Document::open(builder.finish())?;
    /// let mut few = 0;
    /// for image in document.page(0).ok_or("no page")?.images() {
    ///     let Some(image) = image.reference else { continue };
    ///     let samples = document.image_samples(image)?.samples;
    ///     few += usize::from(samples.iter().collect::<BTreeSet<_>>().len() <= 2);
    /// }
    /// assert_eq!(few, 1);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    pub fn image_samples(&self, image: ObjRef) -> Result<ImageSamples, SampleRefusal> {
        let reader = PageResources::unscoped(&self.inner, Operation::new(None));
        reader.image_samples_if(image, |_| Ok(()))
    }
}

/// Values a pixel has in `space`, where the space says or a family its name
/// alone still says: a bare `/CalRGB` has lost its white point and not its
/// three components, which are the count the renderer reads it by.
pub(crate) fn space_components(space: &ImageSpace) -> Option<u8> {
    match space {
        // 8.6.5.5: `/N` shall be 1, 3 or 4.
        ImageSpace::Icc { components, .. } => {
            matches!(components, 1 | 3 | 4).then_some(*components)
        }
        ImageSpace::Unreadable { family } => match family.as_slice() {
            b"DeviceGray" | b"CalGray" => Some(1),
            b"DeviceRGB" | b"CalRGB" | b"Lab" => Some(3),
            b"DeviceCMYK" => Some(4),
            _ => None,
        },
        stated => stated.components().filter(|count| *count > 0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A space has the components it states, or those its family's name alone
    /// still says; a profile has the three counts 8.6.5.5 allows and no other,
    /// and a space with no components of its own has none.
    #[test]
    fn a_space_counts_its_components_or_has_none_to_count() {
        let icc = |components| ImageSpace::Icc {
            components,
            alternate: None,
            profile: Vec::new(),
        };
        let bare = |family: &[u8]| ImageSpace::Unreadable {
            family: family.to_vec(),
        };
        for (space, want) in [
            (ImageSpace::DeviceGray, Some(1)),
            (ImageSpace::DeviceCmyk, Some(4)),
            (icc(1), Some(1)),
            (icc(2), None),
            (icc(3), Some(3)),
            (icc(4), Some(4)),
            (bare(b"CalGray"), Some(1)),
            (bare(b"CalRGB"), Some(3)),
            (bare(b"Lab"), Some(3)),
            (bare(b"DeviceCMYK"), Some(4)),
            (bare(b"Pattern"), None),
            (bare(b"Cs1"), None),
        ] {
            assert_eq!(space_components(&space), want, "{space:?}");
        }
    }
}
