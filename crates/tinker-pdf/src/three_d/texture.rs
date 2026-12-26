//! The images of an artwork's textures, read by the engine's own decoders and
//! brought to a byte for each channel (`docs/design/3d.md`, "Textures").

use tinker_pdf_3d::{Budget, Image, ImageFormat, Refused, TextureChannels};
use tinker_pdf_filters::{
    jpeg_decode_counted, png_decode_counted, tiff_decode_counted, JpegColor, JpegError, Limits,
    PngColour, PngError, TiffColour, TiffError, Warning,
};
use tinker_pdf_raster::canvas::{cmyk_to_rgb, lab_to_rgb};

/// Reads an image of a texture. Which decoder reads it goes by its own first
/// bytes, whatever the artwork says it is.
///
/// One that breaks off is refused, as a texture is on a surface whole or not at
/// all, and so is named as missing.
pub(super) fn decoded(_: ImageFormat, bytes: &[u8], budget: &mut Budget) -> Result<Image, Refused> {
    let most = usize::try_from(budget.bytes()).unwrap_or(usize::MAX);
    let (image, steps) = match bytes {
        [0x89, b'P', b'N', b'G', ..] => png(bytes, most),
        [b'I', b'I', 42 | 43, 0, ..] | [b'M', b'M', 0, 42 | 43, ..] => tiff(bytes, most),
        _ => jpeg(bytes, most),
    };
    budget.sample(steps)?;
    image
}

fn png(bytes: &[u8], most: usize) -> (Result<Image, Refused>, u64) {
    let (image, steps) = png_decode_counted(bytes, &Limits::new(most));
    let image = image.map_err(|why| match why {
        PngError::ExceedsOutputLimit { .. } | PngError::TooManySamples { .. } => Refused::TooLarge,
        PngError::MissingImageData => Refused::CutOff,
        _ => Refused::Broken,
    });
    let image = image.and_then(|image| {
        whole(image.complete)?;
        Ok(Image {
            width: image.width,
            height: image.height,
            channels: match image.colour {
                PngColour::Grey => TextureChannels::Grey,
                PngColour::GreyAlpha => TextureChannels::GreyAlpha,
                PngColour::Rgb => TextureChannels::Rgb,
                PngColour::Rgba => TextureChannels::Rgba,
            },
            samples: narrowed(image.data, image.bits_per_component),
        })
    });
    (image, steps)
}

fn tiff(bytes: &[u8], most: usize) -> (Result<Image, Refused>, u64) {
    let (image, steps) = tiff_decode_counted(bytes, &Limits::new(most));
    let image = image.map_err(|why| match why {
        TiffError::ExceedsOutputLimit { .. } | TiffError::TooManySamples { .. } => {
            Refused::TooLarge
        }
        TiffError::UnsupportedCompression(_)
        | TiffError::UnsupportedPhotometric(_)
        | TiffError::UnsupportedInkSet(_)
        | TiffError::UnsupportedSubsampling { .. }
        | TiffError::UnsupportedBitDepth(_)
        | TiffError::UnequalBitDepths
        | TiffError::UnsupportedSampleFormat(_)
        | TiffError::UnsupportedPredictor(_)
        | TiffError::UnsupportedPlanarConfiguration(_) => Refused::Undecoded,
        TiffError::UnreadableDirectory | TiffError::NoImageData => Refused::CutOff,
        _ => Refused::Broken,
    });
    let image = image.and_then(|image| {
        whole(image.complete)?;
        let samples = narrowed(image.data, image.bits_per_component);
        let (channels, samples) = match image.colour {
            TiffColour::Grey => (TextureChannels::Grey, samples),
            TiffColour::GreyAlpha => (TextureChannels::GreyAlpha, samples),
            TiffColour::Rgb => (TextureChannels::Rgb, samples),
            TiffColour::Rgba => (TextureChannels::Rgba, samples),
            TiffColour::Cmyk => (TextureChannels::Rgb, seen(&samples, 4, ink)),
            TiffColour::CmykAlpha => (TextureChannels::Rgba, seen(&samples, 5, ink)),
            TiffColour::Lab => (TextureChannels::Rgb, seen(&samples, 3, lab)),
            TiffColour::LabAlpha => (TextureChannels::Rgba, seen(&samples, 4, lab)),
            // What inks look like that are not CMYK's, nothing here says.
            TiffColour::Inks(_) | TiffColour::InksAlpha(_) => return Err(Refused::Undecoded),
        };
        Ok(Image {
            width: image.width,
            height: image.height,
            channels,
            samples,
        })
    });
    (image, steps)
}

fn jpeg(bytes: &[u8], most: usize) -> (Result<Image, Refused>, u64) {
    let (image, steps) = jpeg_decode_counted(bytes, most);
    let image = image.map_err(|why| match why {
        JpegError::Lossless
        | JpegError::Differential
        | JpegError::UnsupportedPrecision
        | JpegError::UnsupportedComponents => Refused::Undecoded,
        JpegError::ExceedsOutputLimit => Refused::TooLarge,
        JpegError::Truncated => Refused::CutOff,
        JpegError::NotJpeg => Refused::Broken,
    });
    let image = image.and_then(|image| {
        whole(!image.warnings.contains(&Warning::TruncatedInput))?;
        let (channels, samples) = match image.color {
            JpegColor::Gray => (TextureChannels::Grey, image.data),
            JpegColor::Rgb => (TextureChannels::Rgb, image.data),
            JpegColor::Cmyk => (TextureChannels::Rgb, seen(&image.data, 4, ink)),
            // A file that stands alone has how much of each ink is not there.
            JpegColor::CmykInverted => {
                let left: Vec<u8> = image.data.iter().map(|part| 255 - part).collect();
                (TextureChannels::Rgb, seen(&left, 4, ink))
            }
        };
        Ok(Image {
            width: image.width,
            height: image.height,
            channels,
            samples,
        })
    });
    (image, steps)
}

fn whole(complete: bool) -> Result<(), Refused> {
    if complete {
        Ok(())
    } else {
        Err(Refused::CutOff)
    }
}

/// Samples of a byte each, of ones that have as many bits as said, eight or
/// sixteen.
fn narrowed(samples: Vec<u8>, bits: u8) -> Vec<u8> {
    if bits < 16 {
        return samples;
    }
    let pairs = samples.chunks_exact(2);
    let nearest = pairs.map(|pair| {
        let wide = pair
            .iter()
            .fold(0, |wide, byte| wide << 8 | u32::from(*byte));
        ((wide * 255 + 32_767) / 65_535) as u8
    });
    nearest.collect()
}

/// The light a pixel is, and those of its samples that say nothing of that.
type ToLight = fn(&[u8]) -> ([u8; 3], &[u8]);

/// Pixels of so many samples as red, green and blue, and whatever `to_light`
/// leaves of one after them, which is its alpha.
fn seen(samples: &[u8], each: usize, to_light: ToLight) -> Vec<u8> {
    let mut out = Vec::with_capacity(samples.len());
    for pixel in samples.chunks_exact(each) {
        let (light, alpha) = to_light(pixel);
        out.extend(light);
        out.extend(alpha);
    }
    out
}

/// The light four inks leave.
fn ink(pixel: &[u8]) -> ([u8; 3], &[u8]) {
    let [c, m, y, k, rest @ ..] = pixel else {
        return ([0; 3], &[]);
    };
    (cmyk_to_rgb(*c, *m, *y, *k).into(), rest)
}

/// The light a lightness and two chromas are, the chromas of offset binary.
fn lab(pixel: &[u8]) -> ([u8; 3], &[u8]) {
    let [l, a, b, rest @ ..] = pixel else {
        return ([0; 3], &[]);
    };
    (lab_to_rgb(*l, *a, *b).into(), rest)
}

#[cfg(test)]
mod tests {
    use tinker_pdf_filters::{
        jpeg_encode, png_encode, png_encode_samples, JpegOptions, JpegSource, JpegSourceColour,
        PngFormat, PngSource,
    };

    use super::*;

    /// A file of one pixel, or of two rows of one where that is asked for, whose
    /// samples have `bits` each: TIFF 6.0's header, one directory, and the
    /// samples after it.
    fn one(photometric: u16, alpha: bool, bits: u16, rows: u32, samples: &[u8]) -> Vec<u8> {
        let count = samples.len() as u16 * 8 / bits;
        let depths = 8 + 2 + 11 * 12 + 4;
        let from = depths + 2 * u32::from(count);
        let mut entries: Vec<(u16, u16, u32, u32)> = vec![
            (256, 4, 1, 1),
            (257, 4, 1, rows),
            // The depths of the samples, one by one, where there is no room.
            match count {
                1 => (258, 3, 1, bits.into()),
                2 => (258, 3, 2, u32::from(bits) << 16 | u32::from(bits)),
                _ => (258, 3, count.into(), depths),
            },
            (259, 3, 1, 1),
            (262, 3, 1, photometric.into()),
            (273, 4, 1, from),
            (277, 3, 1, count.into()),
            (278, 4, 1, rows),
            (279, 4, 1, samples.len() as u32 * rows),
            (284, 3, 1, 1),
        ];
        // An alpha that nothing has been multiplied by; or one more tag that says
        // what is so without it.
        entries.push(if alpha {
            (338, 3, 1, 2)
        } else {
            (339, 3, 1, 1)
        });
        let mut out = b"II*\0\x08\0\0\0".to_vec();
        out.extend((entries.len() as u16).to_le_bytes());
        for (tag, kind, count, value) in entries {
            out.extend(tag.to_le_bytes());
            out.extend(kind.to_le_bytes());
            out.extend(count.to_le_bytes());
            out.extend(value.to_le_bytes());
        }
        out.extend([0; 4]);
        out.extend((0..count).flat_map(|_| bits.to_le_bytes()));
        out.extend(samples);
        out
    }

    fn read(bytes: &[u8]) -> Result<Image, Refused> {
        // Nothing goes by what it is said to be.
        decoded(ImageFormat::Tiff, bytes, &mut Budget::new())
    }

    #[track_caller]
    fn holds(bytes: &[u8], channels: TextureChannels, samples: &[u8]) {
        let image = read(bytes).expect("an image");
        assert_eq!((image.width, image.height), (1, 1));
        assert_eq!((image.channels, &image.samples[..]), (channels, samples));
    }

    fn a_png(colour: PngColour, data: &[u8]) -> Vec<u8> {
        let source = PngSource {
            width: 1,
            height: 1,
            colour,
            stride: data.len(),
            data,
        };
        png_encode(&source).expect("encodes")
    }

    #[test]
    fn a_png_has_the_channels_it_says() {
        let [grey, both, rgb, rgba] = [&[7][..], &[7, 8], &[7, 8, 9], &[7, 8, 9, 10]];
        holds(&a_png(PngColour::Grey, grey), TextureChannels::Grey, grey);
        let channels = TextureChannels::GreyAlpha;
        holds(&a_png(PngColour::GreyAlpha, both), channels, both);
        holds(&a_png(PngColour::Rgb, rgb), TextureChannels::Rgb, rgb);
        holds(&a_png(PngColour::Rgba, rgba), TextureChannels::Rgba, rgba);
        // Sixteen bits go to the nearest of eight, and half of all there is falls
        // between these first two.
        let wide = [0x7F, 0xFF, 0x80, 0x00, 0xFF, 0xFF];
        let format = PngFormat {
            width: 1,
            height: 1,
            colour_type: 2,
            bit_depth: 16,
            palette: &[],
            transparency: None,
            profile: None,
        };
        let wide = png_encode_samples(&format, 6, &wide).expect("encodes");
        holds(&wide, TextureChannels::Rgb, &[127, 128, 255]);
    }

    #[test]
    fn a_tiff_is_brought_to_light() {
        let rgb = TextureChannels::Rgb;
        let rgba = TextureChannels::Rgba;
        holds(&one(1, false, 8, 1, &[7]), TextureChannels::Grey, &[7]);
        let both = TextureChannels::GreyAlpha;
        holds(&one(1, true, 8, 1, &[7, 8]), both, &[7, 8]);
        holds(&one(2, false, 8, 1, &[7, 8, 9]), rgb, &[7, 8, 9]);
        holds(&one(2, true, 8, 1, &[7, 8, 9, 10]), rgba, &[7, 8, 9, 10]);
        // Two bytes, the lower first.
        let wide = [0xFF, 0xFF, 0, 0, 0x00, 0x80];
        holds(&one(2, false, 16, 1, &wide), rgb, &[255, 0, 128]);
        // All of the cyan and a fifth of the black leaves four fifths of the
        // green and the blue.
        holds(&one(5, false, 8, 1, &[255, 0, 0, 51]), rgb, &[0, 204, 204]);
        let inks = [0, 255, 255, 0, 77];
        holds(&one(5, true, 8, 1, &inks), rgba, &[255, 0, 0, 77]);
        // As light as it gets without a chroma, in two's complement, and as dark.
        holds(&one(8, false, 8, 1, &[255, 0, 0]), rgb, &[255; 3]);
        holds(&one(8, true, 8, 1, &[0, 0, 0, 77]), rgba, &[0, 0, 0, 77]);
    }

    #[test]
    fn a_jpeg_is_brought_to_light() {
        let of = |colour: JpegSourceColour, data: &[u8]| {
            let source = JpegSource {
                width: 8,
                height: 8,
                colour,
                stride: data.len() / 8,
                data,
            };
            let file = jpeg_encode(&source, &JpegOptions::default()).expect("encodes");
            let image = read(&file).expect("an image");
            assert_eq!((image.width, image.height), (8, 8));
            (image.channels, image.samples)
        };
        // One colour all over comes back to within a step or two.
        let (channels, samples) = of(JpegSourceColour::Gray, &[200; 64]);
        assert_eq!(channels, TextureChannels::Grey);
        assert!(samples.iter().all(|part| part.abs_diff(200) < 3));
        let orange = [240, 130, 20];
        let (channels, samples) = of(JpegSourceColour::Rgb, &orange.repeat(64));
        assert_eq!((channels, samples.len()), (TextureChannels::Rgb, 192));
        let mut parts = samples.iter().zip(orange.iter().cycle());
        assert!(parts.all(|(part, own)| part.abs_diff(*own) < 6));
    }

    #[test]
    fn what_is_no_whole_image_says_why() {
        let png = a_png(PngColour::Rgb, &[7, 8, 9]);
        let mut tall = one(1, false, 8, 2, &[7]);
        assert_eq!(read(&tall), Err(Refused::CutOff));
        tall.push(8);
        assert_eq!(read(&tall).map(|image| image.samples), Ok(vec![7, 8]));
        assert_eq!(read(&png[..20]), Err(Refused::Broken));
        assert_eq!(read(b"no image"), Err(Refused::Broken));
        assert_eq!(read(b""), Err(Refused::Broken));
        // Squeezed in a way nothing here knows.
        let mut squeezed = one(1, false, 8, 1, &[7]);
        let at = 10 + 3 * 12 + 8;
        assert_eq!(squeezed[at], 1);
        squeezed[at] = 99;
        assert_eq!(read(&squeezed), Err(Refused::Undecoded));

        // Neither more bytes than are left nor more work.
        let less = |file: &[u8], bytes, samples| {
            let mut budget = Budget::of(bytes, 0).drawing(samples);
            decoded(ImageFormat::Png, file, &mut budget)
        };
        assert_eq!(less(&png, 2, 1000), Err(Refused::TooLarge));
        assert_eq!(less(&png, 3, 1), Err(Refused::TooLong));
        assert!(less(&png, 3, 1000).is_ok());
        let grey = JpegSource {
            width: 8,
            height: 8,
            colour: JpegSourceColour::Gray,
            stride: 8,
            data: &[200; 64],
        };
        let jpeg = jpeg_encode(&grey, &JpegOptions::default()).expect("encodes");
        assert_eq!(less(&jpeg, 63, 10_000), Err(Refused::TooLarge));
        assert!(less(&jpeg, 64, 10_000).is_ok());
    }
}
