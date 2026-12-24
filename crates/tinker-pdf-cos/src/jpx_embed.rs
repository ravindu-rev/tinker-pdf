//! A JPEG 2000 file, or a bare codestream, becomes an image XObject.
//!
//! ISO 32000-1 7.4.9 has `/JPXDecode` read "a full JPX file structure", of the
//! baseline features and with a colour a reader has to know: an enumerated one
//! or an ICC profile. So a JP2 file is placed as its own bytes, and a bare
//! codestream (ITU-T T.800 Annex A), which says nothing of what its components
//! are, is put into the smallest JP2 file there is, each of its own bytes kept:
//!
//! | A JPEG 2000 image | Route |
//! | --- | --- |
//! | A JP2 file of one, three or four colour channels | **pass through** |
//! | A codestream of one component, or of three, of unsigned samples | **pass through**, as grey or as sRGB in a JP2 file |
//! | A codestream of four components, or of signed samples | decode: a JP2 file has no name for the first, and says nothing of what the second's zero is |
//! | A JPX file (ITU-T T.801 Annex M) with more in it than a JP2 file has: other codestreams, layers composed, a transparent colour | decode: the picture this engine reads is one of what such a file has to show, and another reader may show another |
//! | A file whose colours are stated in no space that a reader of `/JPXDecode` has to know | refused |
//! | One of the last three to be decoded whose colours only their file can say: luminance and colour differences, or a space that no device has | refused |
//! | Of another number of colour channels, or whose colours are multiplied by its opacity | refused |
//!
//! Its opacity channel, if it has one, is written as a soft mask beside it:
//! whoever draws the image passes over the one in the file unless the
//! dictionary says otherwise (Table 89, `/SMaskInData`).

use core::fmt;

use tinker_pdf_filters::{
    jp2_file, jpx_colours, jpx_decode_attributed, jpx_decode_request, jpx_header, zlib_compress,
    JpxColour, JpxColourSpec, JpxRefusal, JpxRequest, Limits,
};

use crate::build::{CompressedImage, ImageColorSpace, ImageData, ImageFilter, SoftMask};

/// Which route a JPEG 2000 image took.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum JpxRoute {
    /// The file is the stream, byte for byte, as `/JPXDecode`.
    PassedThrough,
    /// The codestream is, byte for byte, the `jp2c` box of the JP2 file that is
    /// the stream.
    Wrapped,
    /// It was decoded to samples, and those were deflated.
    Decoded,
}

/// Why a JPEG 2000 image is none a document holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JpxImageError {
    /// It does not read, for the reason inside.
    Unread(JpxRefusal),
    /// It has this many colour channels, which no device colour space has.
    Channels(u8),
    /// It is in a colour space that a reader of `/JPXDecode` need not know, or in
    /// one that no device has while its file cannot go in to say so.
    Colour(JpxColour),
    /// Its colours are multiplied by its opacity already, and a soft mask would
    /// multiply them again.
    Premultiplied,
}

impl fmt::Display for JpxImageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            JpxImageError::Unread(refusal) => {
                write!(
                    f,
                    "it is a JPEG 2000 image that does not read: {}",
                    refusal.warning()
                )
            }
            JpxImageError::Channels(channels) => {
                write!(f, "it is a JPEG 2000 image of {channels} colour channels")
            }
            JpxImageError::Colour(colour) => {
                write!(
                    f,
                    "it is a JPEG 2000 image in a colour space no document names: {colour:?}"
                )
            }
            JpxImageError::Premultiplied => {
                f.write_str("its colours are multiplied by its opacity already")
            }
        }
    }
}

impl core::error::Error for JpxImageError {}

/// A JPEG 2000 image prepared for [`crate::DocumentBuilder::add_image`].
pub struct JpxImageData {
    width: u32,
    height: u32,
    /// What the samples decode to, 8 or 16; for [`JpxRoute::Decoded`] what they
    /// are written in, and otherwise nothing a dictionary states.
    bits_per_component: u8,
    space: ImageColorSpace<'static>,
    data: Vec<u8>,
    /// Its opacity channel, deflated.
    opacity: Option<Vec<u8>>,
    route: JpxRoute,
    complete: bool,
}

impl JpxImageData {
    /// What to hand [`crate::DocumentBuilder::add_image`].
    #[must_use]
    pub fn image(&self) -> ImageData<'_> {
        ImageData::Compressed(CompressedImage {
            width: self.width,
            height: self.height,
            // The file says both, and `ImageFilter::Jpx` keeps them out of the
            // dictionary.
            bits_per_component: self.bits_per_component,
            color_space: self.space,
            filter: Some(match self.route {
                JpxRoute::PassedThrough | JpxRoute::Wrapped => ImageFilter::Jpx,
                JpxRoute::Decoded => ImageFilter::Flate,
            }),
            data: &self.data,
            color_key_mask: None,
            soft_mask: self.opacity.as_ref().map(|data| SoftMask {
                width: self.width,
                height: self.height,
                bits_per_component: self.bits_per_component,
                filter: Some(ImageFilter::Flate),
                data,
            }),
        })
    }

    /// Width in pixels.
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// Height in pixels.
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// Which route the image took.
    #[must_use]
    pub const fn route(&self) -> JpxRoute {
        self.route
    }

    /// Whether nothing of the picture is missing.
    #[must_use]
    pub const fn complete(&self) -> bool {
        self.complete
    }
}

/// Reads a JPEG 2000 file or codestream and prepares it for embedding.
///
/// `limits` bounds what is decoded: the whole of an image that is written anew
/// or whose opacity is, and of any other the smallest picture it has, which
/// says whether it is whole.
///
/// # Errors
/// [`JpxImageError`], for an image that does not read or that no document holds.
pub fn jpx_image(bytes: &[u8], limits: &Limits) -> Result<JpxImageData, JpxImageError> {
    let header = jpx_header(bytes, limits).map_err(JpxImageError::Unread)?;
    let space = match header.components {
        1 => ImageColorSpace::DeviceGray,
        3 => ImageColorSpace::DeviceRgb,
        4 => ImageColorSpace::DeviceCmyk,
        channels => return Err(JpxImageError::Channels(channels)),
    };
    let is_stated = header.colour != JpxColour::Unstated;
    if is_stated && !states_a_known_colour(bytes) {
        return Err(JpxImageError::Colour(header.colour));
    }
    let (data, route) = if !header.plain {
        (Vec::new(), JpxRoute::Decoded)
    } else if !bytes.starts_with(&[0xFF, 0x4F]) {
        (bytes.to_vec(), JpxRoute::PassedThrough)
    } else if let Some(file) = jp2_file(bytes) {
        (file, JpxRoute::Wrapped)
    } else {
        (Vec::new(), JpxRoute::Decoded)
    };
    // Its samples are written in the space of a device, and these are of none.
    let is_of_no_device = matches!(
        header.colour,
        JpxColour::Sycc | JpxColour::EYcc | JpxColour::Other
    );
    if route == JpxRoute::Decoded && is_of_no_device {
        return Err(JpxImageError::Colour(header.colour));
    }
    let whole = header.opacity || route == JpxRoute::Decoded;
    let request = JpxRequest {
        discard: if whole { 0 } else { header.levels },
        ..JpxRequest::default()
    };
    let decoded = jpx_decode_request(bytes, limits, &request, &mut Vec::new());
    let (image, _) = decoded.map_err(|_| {
        // The same decode by the door that says which refusal it was.
        let refusal = jpx_decode_attributed(bytes, limits).err();
        JpxImageError::Unread(refusal.unwrap_or(JpxRefusal::Truncated("the image's samples")))
    })?;
    let opacity = match image.opacity {
        Some(channel) if channel.premultiplied => return Err(JpxImageError::Premultiplied),
        channel => channel.map(|channel| zlib_compress(&channel.samples)),
    };
    Ok(JpxImageData {
        width: header.width,
        height: header.height,
        bits_per_component: header.precision,
        space,
        data: match route {
            JpxRoute::Decoded => zlib_compress(&image.samples),
            JpxRoute::PassedThrough | JpxRoute::Wrapped => data,
        },
        opacity,
        route,
        complete: !image.truncated,
    })
}

/// Whether a reader of `/JPXDecode` has to know one of the colours that the JPEG 2000
/// file `bytes` states (ISO 32000-1 7.4.9): those of JPX baseline (ITU-T T.801
/// M.9.2.4) but CIEJab, and CMYK.
pub(crate) fn states_a_known_colour(bytes: &[u8]) -> bool {
    let is_known = |spec: &JpxColourSpec<'_>| match *spec {
        JpxColourSpec::Profile(_) => true,
        // CMYK, CIELab, sRGB, its grey, sYCC, e-sRGB, ROMM-RGB and e-sYCC.
        JpxColourSpec::Enumerated { space, .. } => {
            matches!(space, 12 | 14 | 16..=18 | 20 | 21 | 24)
        }
    };
    jpx_colours(bytes).iter().any(is_known)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tinker_pdf_filters::{
        flate_decode, jpx_decode, jpx_encode, JpxContainer, JpxOptions, JpxSource,
    };

    const CAP: Limits = Limits::new(1 << 22);

    /// Twenty by nine pixels of `components` bytes, no two alike.
    fn pixels(components: u16) -> Vec<u8> {
        let count = 20 * 9 * u32::from(components);
        (0..count).map(|at| (at * 7 + at / 60) as u8).collect()
    }

    fn coded(components: u16, colour: JpxColour, container: JpxContainer) -> Vec<u8> {
        let pixels = pixels(components);
        let source = JpxSource {
            width: 20,
            height: 9,
            components,
            precision: 8,
            signed: false,
            colour,
            stride: 20 * usize::from(components),
            data: &pixels,
        };
        let options = JpxOptions {
            container,
            ..JpxOptions::default()
        };
        jpx_encode(&source, &options).expect("it encodes")
    }

    fn data(image: &JpxImageData) -> (Option<ImageFilter>, ImageColorSpace<'_>, &[u8]) {
        let ImageData::Compressed(held) = image.image() else {
            panic!("a JPEG 2000 image goes in as one that is coded");
        };
        assert_eq!((held.width, held.height), (20, 9));
        (held.filter, held.color_space, held.data)
    }

    fn boxed(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let length = u32::try_from(body.len() + 8).expect("a small box");
        [&length.to_be_bytes()[..], name, body].concat()
    }

    /// Three components in a JP2 file whose `colr` box has `space` for its `EnumCS`
    /// (I.5.3.3).
    fn in_space(space: u8) -> Vec<u8> {
        let mut file = coded(3, JpxColour::Srgb, JpxContainer::Jp2);
        let colr = file.windows(4).position(|name| name == b"colr");
        file[colr.expect("a colour") + 4 + 3 + 3] = space;
        file
    }

    /// **A JP2 file is the stream, byte for byte, and a codestream is that file's
    /// codestream, byte for byte** (7.4.9 has the filter read a whole file): the
    /// samples a reader draws are the ones that were coded.
    #[test]
    fn a_file_goes_in_as_it_is_and_a_codestream_in_the_file_it_needs() {
        for (components, colour, space) in [
            (1, JpxColour::Greyscale, ImageColorSpace::DeviceGray),
            (3, JpxColour::Srgb, ImageColorSpace::DeviceRgb),
        ] {
            let file = coded(components, colour, JpxContainer::Jp2);
            let image = jpx_image(&file, &CAP).expect("it reads");
            assert_eq!(image.route(), JpxRoute::PassedThrough);
            assert!(image.complete());
            let placed = (Some(ImageFilter::Jpx), space, &file[..]);
            assert_eq!(data(&image), placed);

            let codestream = coded(components, colour, JpxContainer::Codestream);
            let image = jpx_image(&codestream, &CAP).expect("it reads");
            assert_eq!(image.route(), JpxRoute::Wrapped);
            let (filter, held, wrapped) = data(&image);
            assert_eq!((filter, held), (placed.0, space));
            // The `jp2c` box is the last, and is the codestream.
            let length = codestream.len() + 8;
            let (_, last) = wrapped.split_at(wrapped.len() - length);
            assert_eq!(last, boxed(b"jp2c", &codestream));
            let drawn = jpx_decode(wrapped, &CAP, &mut Vec::new()).expect("it decodes");
            assert_eq!(drawn.samples, pixels(components));
        }
    }

    /// **What a file or a codestream leaves unsaid is not left to a reader**: a
    /// codestream of four components, and a file that has layers to be composed,
    /// go in as their samples.
    #[test]
    fn an_image_a_reader_might_take_otherwise_is_decoded() {
        let grey = coded(1, JpxColour::Greyscale, JpxContainer::Jp2);
        // A `comp` box behind the codestream (T.801 M.11.10).
        let composed = [grey, boxed(b"comp", &[0; 8])].concat();
        let four = coded(4, JpxColour::Unstated, JpxContainer::Codestream);
        for (components, file) in [(1, composed), (4, four)] {
            let image = jpx_image(&file, &CAP).expect("it reads");
            assert_eq!(image.route(), JpxRoute::Decoded, "{components}");
            let (filter, _, deflated) = data(&image);
            assert_eq!(filter, Some(ImageFilter::Flate));
            let samples = flate_decode(deflated, &CAP, None).expect("it inflates");
            assert_eq!(samples.data, pixels(components));
        }
    }

    /// **Colours that only the file says are not written without it**: luminance and
    /// colour differences, and a space that no device has, are refused where the
    /// image would go in as its samples, which the dictionary calls a device's.
    #[test]
    fn samples_of_no_device_do_not_go_in_without_their_file() {
        for (space, of_no_device) in [
            (16, None),
            (18, Some(JpxColour::Sycc)),
            (20, Some(JpxColour::Other)),
            (24, Some(JpxColour::EYcc)),
        ] {
            let file = in_space(space);
            let whole = jpx_image(&file, &CAP).map(|image| image.route());
            assert_eq!(whole, Ok(JpxRoute::PassedThrough), "EnumCS {space}");
            // A `comp` box behind the codestream (T.801 M.11.10).
            let composed = [file, boxed(b"comp", &[0; 8])].concat();
            let taken = jpx_image(&composed, &CAP).map(|image| image.route());
            let refused = |colour| Err(JpxImageError::Colour(colour));
            let wanted = of_no_device.map_or(Ok(JpxRoute::Decoded), refused);
            assert_eq!(taken, wanted, "EnumCS {space}");
        }
    }

    /// Two components, a colour space that no reader of a document has to know,
    /// and bytes that are neither shape are refused by name; and an image cut
    /// short does not pass for a whole one.
    #[test]
    fn an_image_no_document_holds_is_refused_by_name() {
        let two = coded(2, JpxColour::Unstated, JpxContainer::Codestream);
        assert_eq!(
            jpx_image(&two, &CAP).err(),
            Some(JpxImageError::Channels(2))
        );
        // Another `EnumCS` where the file has 16 for sRGB (I.5.3.3): 1, YCbCr(1), 19,
        // CIEJab, and one that no table has are none a reader has to know, and 20, 21 and
        // 24, e-sRGB, ROMM-RGB and e-sYCC, are.
        for (space, is_known) in [
            (1, false),
            (19, false),
            (99, false),
            (20, true),
            (21, true),
            (24, true),
        ] {
            let taken = jpx_image(&in_space(space), &CAP).map(|image| image.route());
            let wanted = match is_known {
                true => Ok(JpxRoute::PassedThrough),
                false => Err(JpxImageError::Colour(JpxColour::Other)),
            };
            assert_eq!(taken, wanted, "EnumCS {space}");
        }
        assert!(matches!(
            jpx_image(b"II*\0", &CAP).err(),
            Some(JpxImageError::Unread(JpxRefusal::Structure(_)))
        ));
        let file = coded(3, JpxColour::Srgb, JpxContainer::Codestream);
        for cut in [60, file.len() / 2, file.len() - 3] {
            let whole = jpx_image(&file[..cut], &CAP).is_ok_and(|image| image.complete());
            assert!(!whole, "cut at {cut} of {}", file.len());
        }
    }
}
