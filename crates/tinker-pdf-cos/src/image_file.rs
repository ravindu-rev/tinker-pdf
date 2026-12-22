//! An image file as an image of a document being built, whichever of the
//! formats this engine reads it is.
//!
//! What a file is, its first bytes say: a name is only what someone called it.

use tinker_pdf_filters::{
    jpeg_decode_strips, jpx_decode_request, jpx_header, zlib_compress, JpegError, JpegLayout,
    JpegScale, JpegSink, JpxHeader, JpxRequest, Limits, Warning,
};

use crate::build::{
    jpeg_shape, CompressedImage, ImageColorSpace, ImageData, ImageFilter, SoftMask,
};
use crate::limits::MAX_DECODED_STREAM;
use crate::{bmp_embed, gif_embed, jxr_embed, png_embed, tiff_embed, webp_embed};

/// What is said of a file that ends before its picture does.
const DAMAGED: &str = "it is damaged, and some of the picture is missing";

/// An image file read, as [`crate::DocumentBuilder::add_image`] takes one.
pub(crate) enum ImageFile {
    /// A JPEG, which a document holds as it is.
    Jpeg(Vec<u8>),
    /// A JPEG 2000 file or codestream, which it holds as it is too.
    Jpx(Box<JpxFile>),
    Png(Box<png_embed::PngImageData>),
    Tiff(Box<tiff_embed::TiffImageData>),
    Jxr(Box<jxr_embed::JxrImageData>),
    /// A GIF, a WebP or a BMP.
    Raster(Box<crate::raster_embed::RasterImageData>),
}

/// A JPEG 2000 file, and what an image dictionary has to say beside it.
pub(crate) struct JpxFile {
    data: Vec<u8>,
    header: JpxHeader,
    space: ImageColorSpace<'static>,
    /// Its opacity channel, deflated. Whoever draws the image passes over the
    /// one in the file unless the dictionary says otherwise (Table 89,
    /// `/SMaskInData`), and draws a mask beside it.
    opacity: Option<Vec<u8>>,
}

impl JpxFile {
    fn read(data: Vec<u8>, limits: &Limits) -> Result<JpxFile, String> {
        let header = jpx_header(&data, limits)
            .map_err(|_| "it is a JPEG 2000 file whose header does not read")?;
        let space = match header.components {
            1 => ImageColorSpace::DeviceGray,
            3 => ImageColorSpace::DeviceRgb,
            4 => ImageColorSpace::DeviceCmyk,
            channels => {
                return Err(format!(
                    "it is a JPEG 2000 file of {channels} colour channels"
                ));
            }
        };
        // Where nothing of it is written anew, the smallest picture it has says
        // whether the file is whole.
        let request = JpxRequest {
            discard: if header.opacity { 0 } else { header.levels },
            ..JpxRequest::default()
        };
        let (image, _) = jpx_decode_request(&data, limits, &request, &mut Vec::new())
            .map_err(|_| "it is a JPEG 2000 file that does not decode")?;
        if image.truncated {
            return Err(DAMAGED.to_owned());
        }
        let opacity = match image.opacity {
            Some(channel) if channel.premultiplied => {
                return Err("its colours are multiplied by its opacity already".to_owned());
            }
            channel => channel.map(|channel| zlib_compress(&channel.samples)),
        };
        Ok(JpxFile {
            data,
            header,
            space,
            opacity,
        })
    }

    fn image(&self) -> CompressedImage<'_> {
        let (width, height) = (self.header.width, self.header.height);
        CompressedImage {
            width,
            height,
            // The file says both, and `ImageFilter::Jpx` keeps them out of the
            // dictionary.
            bits_per_component: self.header.precision,
            color_space: self.space,
            filter: Some(ImageFilter::Jpx),
            data: &self.data,
            color_key_mask: None,
            soft_mask: self.opacity.as_ref().map(|data| SoftMask {
                width,
                height,
                bits_per_component: self.header.precision,
                filter: Some(ImageFilter::Flate),
                data,
            }),
        }
    }
}

impl ImageFile {
    /// Reads `bytes`; or says why they are no image a document can hold whole.
    pub(crate) fn read(bytes: Vec<u8>) -> Result<ImageFile, String> {
        let limits = Limits::new(MAX_DECODED_STREAM);
        let (image, complete) = if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
            let complete = jpeg_is_whole(&bytes, &limits)?;
            (ImageFile::Jpeg(bytes), complete)
        } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            let png = png_embed::png_image(&bytes, &limits).map_err(|error| error.to_string())?;
            let complete = png.complete();
            (ImageFile::Png(Box::new(png)), complete)
        } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
            raster(gif_embed::gif_image(&bytes, &limits))?
        } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
            raster(webp_embed::webp_image(&bytes, &limits))?
        } else if [b"II*\0", b"MM\0*", b"II+\0", b"MM\0+"]
            .iter()
            .any(|magic| bytes.starts_with(*magic))
        {
            let tiff =
                tiff_embed::tiff_image(&bytes, &limits).map_err(|error| error.to_string())?;
            let complete = tiff.complete();
            (ImageFile::Tiff(Box::new(tiff)), complete)
        } else if bytes.starts_with(b"II\xBC\x01") {
            let jxr = jxr_embed::jxr_image(&bytes, &limits).map_err(|error| error.to_string())?;
            let complete = jxr.complete();
            (ImageFile::Jxr(Box::new(jxr)), complete)
        } else if bytes.starts_with(b"\0\0\0\x0CjP  \r\n\x87\n")
            || bytes.starts_with(&[0xFF, 0x4F, 0xFF, 0x51])
        {
            let jpx = JpxFile::read(bytes, &limits)?;
            (ImageFile::Jpx(Box::new(jpx)), true)
        } else if bytes.starts_with(b"BM") {
            raster(bmp_embed::bmp_image(&bytes, &limits))?
        } else {
            return Err(
                "its first bytes are those of no image format there is a reader for".into(),
            );
        };
        if !complete {
            return Err(DAMAGED.to_owned());
        }
        match image.image() {
            ImageData::Compressed(held) if !held.holds_together() => {
                Err("what it says of its colours or its samples is no image's".to_owned())
            }
            _ => Ok(image),
        }
    }

    /// The image.
    pub(crate) fn image(&self) -> ImageData<'_> {
        match self {
            ImageFile::Jpeg(bytes) => ImageData::Jpeg(bytes),
            ImageFile::Jpx(jpx) => ImageData::Compressed(jpx.image()),
            ImageFile::Png(png) => png.image(),
            ImageFile::Tiff(tiff) => tiff.image(),
            ImageFile::Jxr(jxr) => jxr.image(),
            ImageFile::Raster(raster) => raster.image(),
        }
    }
}

/// Whether nothing of the picture is missing from a JPEG; or why no document
/// holds one like it.
fn jpeg_is_whole(jpeg: &[u8], limits: &Limits) -> Result<bool, String> {
    struct Nowhere;
    impl JpegSink for Nowhere {
        fn begin(&mut self, _: JpegLayout) {}
        fn strip(&mut self, _: u32, _: u32, _: &[u8]) {}
    }

    let Some((width @ 1.., height @ 1.., components @ (1 | 3 | 4))) = jpeg_shape(jpeg) else {
        return Err("it is a JPEG whose frame header does not read".to_owned());
    };
    let samples = u64::from(width) * u64::from(height) * u64::from(components);
    if usize::try_from(samples).map_or(true, |samples| samples > limits.max_output) {
        // Not decoded here, and nothing says that it is damaged.
        return Ok(true);
    }
    // 7.4.8 and Table 89: what `DCTDecode` reads is of 8 bits a component, and
    // neither lossless nor hierarchical.
    let unheld = || {
        "it is a JPEG of a kind that no document holds: lossless, hierarchical, or of more \
         than 8 bits a component"
            .to_owned()
    };
    match jpeg_decode_strips(jpeg, limits.max_output, JpegScale::Eighth, &mut Nowhere) {
        Ok(frame) => match frame.warnings.first() {
            None => Ok(true),
            Some(Warning::TruncatedInput) => Ok(false),
            Some(_) => Err(unheld()),
        },
        Err(JpegError::Truncated) => Ok(false),
        Err(_) => Err(unheld()),
    }
}

/// A decoded GIF, WebP or BMP, and whether nothing of it is missing.
fn raster<E: core::fmt::Display>(
    read: Result<crate::raster_embed::RasterImageData, E>,
) -> Result<(ImageFile, bool), String> {
    let raster = read.map_err(|error| error.to_string())?;
    let complete = raster.complete();
    Ok((ImageFile::Raster(Box::new(raster)), complete))
}

#[cfg(test)]
mod tests {
    use super::*;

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

    /// Why `bytes` are no image.
    fn refused(bytes: &[u8]) -> String {
        match ImageFile::read(bytes.to_vec()) {
            Ok(_) => panic!("an image of {} bytes", bytes.len()),
            Err(reason) => reason,
        }
    }

    /// The width, the height and whether there is a soft mask of what a
    /// document is given of `bytes`.
    fn held(bytes: &[u8]) -> (u32, u32, bool) {
        let file = ImageFile::read(bytes.to_vec());
        let file = file.unwrap_or_else(|reason| panic!("{reason}"));
        match file.image() {
            ImageData::Jpeg(held) => {
                assert_eq!(held, bytes, "as it is");
                let (width, height, _) = jpeg_shape(held).expect("its header reads");
                (width, height, false)
            }
            ImageData::Compressed(image) => (image.width, image.height, image.soft_mask.is_some()),
            ImageData::Rgb8 { width, height, .. } | ImageData::Gray8 { width, height, .. } => {
                (width, height, false)
            }
        }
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
        ] {
            assert_eq!(held(file), shape, "{format}");
        }
        assert!(refused(b"%PDF-1.7").contains("no image format"));
        assert!(refused(b"").contains("no image format"));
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
        ] {
            for quarters in 0..4 {
                let cut = &file[..file.len() * quarters / 4];
                assert!(!refused(cut).is_empty(), "{format}, {quarters} quarters");
            }
        }
        // Its header is whole, and says so of the picture.
        assert_eq!(refused(&JPEG[..JPEG.len() * 3 / 4]), DAMAGED);
    }

    /// A JPEG that `DCTDecode` does not read is refused, by what it is: a
    /// lossless one, and one of 12 bits a component.
    #[test]
    fn a_jpeg_no_document_holds_is_refused() {
        let frame = JPEG.windows(2).position(|marker| marker == [0xFF, 0xC0]);
        let frame = frame.expect("a baseline frame");
        for (at, byte) in [(frame + 1, 0xC3), (frame + 4, 12)] {
            let mut other = JPEG.to_vec();
            other[at] = byte;
            let reason = refused(&other);
            assert!(reason.contains("no document holds"), "{at}: {reason}");
        }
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
        let limits = Limits::new(MAX_DECODED_STREAM);
        let file = ImageFile::read(with_opacity(1)).expect("an image");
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
        let grey = jpx_decode_request(CODESTREAM, &limits, &JpxRequest::default(), &mut Vec::new());
        let (grey, _) = grey.expect("it decodes");
        let expected: Vec<u8> = grey.samples.iter().map(|s| s.wrapping_mul(3)).collect();
        let held = tinker_pdf_filters::flate_decode(mask.data, &limits, None);
        assert_eq!(held.expect("it inflates").data, expected);

        let reason = refused(&with_opacity(2));
        assert!(reason.contains("multiplied by its opacity"), "{reason}");
    }
}
