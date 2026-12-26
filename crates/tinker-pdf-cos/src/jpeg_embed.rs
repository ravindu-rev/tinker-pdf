//! A JPEG file becomes an image XObject.
//!
//! `/DCTDecode` reads less than ITU-T T.81 writes. ISO 32000-1 7.4.8 has it
//! read the baseline process and the progressive one, each component of eight
//! bits, and Table 13 the colour transform of three components or four. Such a
//! file is placed as its own bytes. This is the module that says which file is
//! one, and what becomes of the others, so that no document holds a stream a
//! reader is not asked to read:
//!
//! | A JPEG | Route |
//! | --- | --- |
//! | Huffman-coded, sequential or progressive, of 8 bits and of one, three or four components | **pass through** |
//! | arithmetic-coded (SOF9, SOF10) | decode |
//! | lossless and Huffman-coded (SOF3), of 2 to 16 bits a component | decode, to 8 or to 16 |
//! | of 12 bits a component | decode, to 16 |
//! | another lossless process of Annex H or a hierarchical one of Annex J, of two components or more than four | refused |
//!
//! What is decoded is written deflated, and nothing of it is lost: a sample of
//! more bits than eight is written in 16, and one of fewer in 8, scaled to that
//! width, to the nearest there is, and is read back from it by a shift.

use tinker_pdf_filters::{
    jpeg_decode_strips, jpeg_decode_wide, zlib_compress, JpegColor, JpegError, JpegLayout,
    JpegScale, JpegSink, JpegTransform, Limits, Warning as FilterWarning,
};

use crate::build::{
    dct_decode_reads, jpeg_shape, CompressedImage, ImageColorSpace, ImageData, ImageFilter,
};

/// Which of the two routes a JPEG took.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum JpegRoute {
    /// The file is the stream, byte for byte, as `/DCTDecode`.
    PassedThrough,
    /// The file was decoded to samples, and those were deflated.
    Decoded,
}

/// A JPEG prepared for [`crate::DocumentBuilder::add_image`].
pub struct JpegImageData {
    width: u32,
    height: u32,
    bits_per_component: u8,
    space: ImageColorSpace<'static>,
    data: Vec<u8>,
    route: JpegRoute,
    complete: bool,
    warnings: Vec<FilterWarning>,
}

impl JpegImageData {
    /// What to hand [`crate::DocumentBuilder::add_image`].
    #[must_use]
    pub fn image(&self) -> ImageData<'_> {
        match self.route {
            JpegRoute::PassedThrough => ImageData::Jpeg(&self.data),
            JpegRoute::Decoded => ImageData::Compressed(CompressedImage {
                width: self.width,
                height: self.height,
                bits_per_component: self.bits_per_component,
                color_space: self.space,
                filter: Some(ImageFilter::Flate),
                data: &self.data,
                color_key_mask: None,
                soft_mask: None,
            }),
        }
    }

    /// Width in pixels, from the frame header.
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// Height in pixels, from the frame header.
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// Which route the file took.
    #[must_use]
    pub const fn route(&self) -> JpegRoute {
        self.route
    }

    /// Whether nothing of the picture is missing.
    ///
    /// A file that is passed through is read at an eighth of its size to say so,
    /// unless its samples are past the ceiling it was read under: then nothing
    /// has read it, and nothing says that it is damaged.
    #[must_use]
    pub const fn complete(&self) -> bool {
        self.complete
    }

    /// Typed leniency records (ruling 10), from the decode.
    #[must_use]
    pub fn warnings(&self) -> &[FilterWarning] {
        &self.warnings
    }
}

/// Reads a JPEG and prepares it for embedding, taking whichever route it needs.
///
/// `limits` bounds the samples of either route: what a file that passes through
/// would be read at, and what the other is decoded to.
///
/// # Errors
/// Any [`JpegError`]: bytes that are no JPEG, a frame of a process `/DCTDecode`
/// does not read and this build does not decode, a component count no device
/// colour space has, and a file that ends before its picture begins.
pub fn jpeg_image(bytes: &[u8], limits: &Limits) -> Result<JpegImageData, JpegError> {
    struct Nowhere;
    impl JpegSink for Nowhere {
        fn begin(&mut self, _: JpegLayout) {}
        fn strip(&mut self, _: u32, _: u32, _: &[u8]) {}
    }

    if !bytes.starts_with(&[0xFF, 0xD8]) {
        return Err(JpegError::NotJpeg);
    }
    let frame = dct_decode_reads(bytes).zip(jpeg_shape(bytes));
    let (reads, (width, height, components)) = frame.ok_or(JpegError::Truncated)?;
    if width == 0 || height == 0 {
        return Err(JpegError::Truncated);
    }
    let space = match components {
        1 => ImageColorSpace::DeviceGray,
        3 => ImageColorSpace::DeviceRgb,
        4 => ImageColorSpace::DeviceCmyk,
        _ => return Err(JpegError::UnsupportedComponents),
    };
    if !reads {
        return decoded(bytes, components, limits);
    }
    let samples = u64::from(width) * u64::from(height) * u64::from(components);
    let within = usize::try_from(samples).is_ok_and(|samples| samples <= limits.max_output);
    let warnings = if within {
        jpeg_decode_strips(bytes, limits.max_output, JpegScale::Eighth, &mut Nowhere)?.warnings
    } else {
        Vec::new()
    };
    Ok(JpegImageData {
        width,
        height,
        bits_per_component: 8,
        space,
        data: bytes.to_vec(),
        route: JpegRoute::PassedThrough,
        complete: !within || whole(bytes, components, &warnings),
        warnings,
    })
}

/// Whether nothing is missing of a file that was decoded with `warnings`: every scan it
/// has is all there, and so is every scan that its picture needs (T.81 B.2.1). The one
/// scan of a sequential frame with all of its components is the only one; after any other
/// there may be more, until the end of the image is marked.
fn whole(bytes: &[u8], components: u8, warnings: &[FilterWarning]) -> bool {
    let mut sequential = false;
    let mut at = 2usize;
    while !warnings.contains(&FilterWarning::TruncatedInput) {
        let rest = bytes.get(at..).unwrap_or_default();
        // The next marker that is no part of a scan's data.
        let marker = rest.windows(2).position(|pair| {
            pair[0] == 0xFF && !matches!(pair[1], 0x00 | 0x01 | 0xD0..=0xD7 | 0xFF)
        });
        let Some(marker) = marker else {
            break;
        };
        match &rest[marker + 1..] {
            [0xD9, ..] => return true,
            [0xDA, _, _, held, ..] if sequential && *held == components => return true,
            [kind, high, low, ..] => {
                sequential |= matches!(kind, 0xC0 | 0xC1 | 0xC3 | 0xC9);
                at += marker + 2 + usize::from(u16::from_be_bytes([*high, *low])).max(2);
            }
            _ => break,
        }
    }
    false
}

/// The route of a file `/DCTDecode` does not read: its samples, deflated.
fn decoded(bytes: &[u8], components: u8, limits: &Limits) -> Result<JpegImageData, JpegError> {
    let wide = jpeg_decode_wide(bytes, limits.max_output, JpegTransform::Unstated)?;
    let complement = wide.color == JpegColor::CmykInverted;
    // The largest sample there is, and the largest of the width it is written in.
    let top = u32::from(u16::MAX) >> (16 - u32::from(wide.precision.clamp(1, 16)));
    let (bits_per_component, full) = if top <= 0xFF { (8, 0xFF) } else { (16, 0xFFFF) };
    let sample = |held: &u16| {
        // An Adobe file of four components holds the complement of its ink, and
        // `/DeviceCMYK` holds the ink.
        let held = u32::from(*held).min(top);
        let held = if complement { top - held } else { held };
        ((held * full + top / 2) / top) as u16
    };
    let samples = wide.samples.iter().map(sample);
    let samples: Vec<u8> = match bits_per_component {
        8 => samples.map(|sample| sample as u8).collect(),
        _ => samples.flat_map(u16::to_be_bytes).collect(),
    };
    Ok(JpegImageData {
        width: wide.width,
        height: wide.height,
        bits_per_component,
        space: match wide.color {
            JpegColor::Gray => ImageColorSpace::DeviceGray,
            JpegColor::Rgb => ImageColorSpace::DeviceRgb,
            JpegColor::Cmyk | JpegColor::CmykInverted => ImageColorSpace::DeviceCmyk,
        },
        data: zlib_compress(&samples),
        route: JpegRoute::Decoded,
        complete: whole(bytes, components, &wide.warnings),
        warnings: wide.warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::written_support::authored;
    use crate::{CosDocument, DocumentBuilder, ObjRef};
    use tinker_pdf_filters::{
        flate_decode, jpeg_decode, jpeg_encode, JpegOptions, JpegProcess, JpegSource,
        JpegSourceColour,
    };

    const CAP: Limits = Limits::new(1 << 20);

    /// The dictionary and the data of the one image a document holds for a
    /// prepared JPEG.
    fn held(jpeg: &JpegImageData) -> (String, Vec<u8>) {
        let mut builder = DocumentBuilder::new();
        assert!(builder.add_image(b"Im0", &jpeg.image()));
        let (width, height) = (f64::from(jpeg.width()), f64::from(jpeg.height()));
        builder.add_page(width, height, |page| {
            page.image(b"Im0", 0.0, 0.0, width, height);
        });
        let bytes = builder.finish();
        let doc: CosDocument = authored("a JPEG on its page", bytes.clone());
        let image = (1..100)
            .map(|number| ObjRef::new(number, 0))
            .find(|r| {
                let subtype = doc.names_table().intern(b"Subtype");
                let image = doc.names_table().intern(b"Image");
                doc.get(*r).is_ok_and(|object| {
                    let dict = object.as_dict().and_then(|dict| dict.get(subtype).cloned());
                    dict.and_then(|value| value.as_name()) == Some(image)
                })
            })
            .expect("an image");
        let at = format!("{} 0 obj", image.num);
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let dict = text.split(&at).nth(1).expect("the object");
        let dict = dict.split("stream").next().expect("its dictionary");
        (dict.to_owned(), doc.stream_raw(image).expect("its data"))
    }

    /// Sixteen by eight pixels, no two rows alike.
    fn coded(colour: JpegSourceColour, process: JpegProcess) -> Vec<u8> {
        let across = 16 * usize::from(colour.components());
        let pixels: Vec<u8> = (0..across * 8)
            .map(|at| (at / across * 25 + at % across * 3) as u8)
            .collect();
        let source = JpegSource {
            width: 16,
            height: 8,
            colour,
            stride: across,
            data: &pixels,
        };
        let options = JpegOptions {
            process,
            ..JpegOptions::default()
        };
        jpeg_encode(&source, &options).expect("it encodes")
    }

    /// Eight by eight pixels of 12 bits a component, each 3 000 or the one below
    /// it, which is how far a decode may be out, coded by hand (T.81 Annex B,
    /// F.1): every component one block, its DC coefficient alone.
    fn of_twelve_bits(components: u8, adobe: bool) -> Vec<u8> {
        let segment = |marker: u8, body: &[u8]| {
            let length = u16::try_from(body.len() + 2).expect("a small segment");
            [&[0xFF, marker][..], &length.to_be_bytes(), body].concat()
        };
        // One code, of one bit.
        let table = |class: u8, symbol: u8| {
            let mut lengths = [0u8; 16];
            lengths[0] = 1;
            segment(0xC4, &[&[class << 4][..], &lengths, &[symbol]].concat())
        };
        let mut frame = vec![12, 0, 8, 0, 8, components];
        let mut scan = vec![components];
        for component in 1..=components {
            frame.extend_from_slice(&[component, 0x11, 0]);
            scan.extend_from_slice(&[component, 0]);
        }
        scan.extend_from_slice(&[0, 63, 0]);
        // 3 000 is 952 over the level that samples of 12 bits are shifted by. A
        // step of 8 makes a unit of the coefficient one of a sample: a category
        // of ten bits, the ten of them, and the end of the block.
        let mut bits = "011101110000".repeat(usize::from(components));
        while bits.len() % 8 != 0 {
            bits.push('1');
        }
        let bytes = bits.as_bytes().chunks(8);
        let data = bytes.map(|byte| byte.iter().fold(0, |held, bit| held << 1 | (bit & 1)));
        [
            vec![0xFF, 0xD8],
            if adobe {
                segment(0xEE, b"Adobe\0\x64\0\0\0\0\0")
            } else {
                Vec::new()
            },
            segment(0xDB, &[&[0][..], &[8; 64]].concat()),
            segment(0xC1, &frame),
            table(0, 10),
            table(1, 0),
            segment(0xDA, &scan),
            data.collect(),
            vec![0xFF, 0xD9],
        ]
        .concat()
    }

    /// **A JPEG that `/DCTDecode` reads is the stream, byte for byte**: of the
    /// baseline process and of the progressive one, in grey and in colour.
    #[test]
    fn a_jpeg_the_filter_reads_is_placed_as_it_is() {
        for (colour, space) in [
            (JpegSourceColour::Gray, "/DeviceGray"),
            (JpegSourceColour::Rgb, "/DeviceRGB"),
        ] {
            for process in [JpegProcess::Baseline, JpegProcess::Progressive] {
                let file = coded(colour, process);
                let jpeg = jpeg_image(&file, &CAP).expect("it reads");
                assert_eq!(jpeg.route(), JpegRoute::PassedThrough);
                assert!(jpeg.complete() && jpeg.warnings().is_empty());
                assert_eq!((jpeg.width(), jpeg.height()), (16, 8));
                let (dict, data) = held(&jpeg);
                assert_eq!(data, file, "{colour:?}, {process:?}");
                assert!(
                    dict.contains("/DCTDecode") && dict.contains(space),
                    "{dict}"
                );

                // One that is cut inside its first scan is still placed, and says
                // that it is not whole; past the ceiling nothing reads it.
                let scan = file.windows(2).position(|marker| marker == [0xFF, 0xDA]);
                let scan = scan.expect("a scan");
                let header = usize::from(u16::from_be_bytes([file[scan + 2], file[scan + 3]]));
                let cut = &file[..scan + 2 + header + 1];
                assert!(!jpeg_image(cut, &CAP).expect("a header").complete());
                // Without the end of the image the only scan is all there is of it,
                // and the last of some may be one of more.
                let unended = &file[..file.len() - 2];
                let unended = jpeg_image(unended, &CAP).expect("a header");
                assert_eq!(unended.complete(), process == JpegProcess::Baseline);
                let unread = jpeg_image(cut, &Limits::new(100)).expect("a header");
                assert!(unread.complete());
            }
        }
    }

    /// **One that it does not read is decoded, and no sample of it changes**: an
    /// arithmetic-coded file, sequential and progressive, lossless ones, and one
    /// of 12 bits a component, whose complement of its ink is turned.
    #[test]
    fn a_jpeg_the_filter_does_not_read_is_decoded() {
        for file in [
            &include_bytes!("../../../fuzz/corpus/jpeg/arithmetic-sequential.jpg")[..],
            include_bytes!("../../../fuzz/corpus/jpeg/arithmetic-progressive.jpg"),
        ] {
            let jpeg = jpeg_image(file, &CAP).expect("it reads");
            assert_eq!(jpeg.route(), JpegRoute::Decoded);
            let (dict, data) = held(&jpeg);
            assert!(dict.contains("/BitsPerComponent 8"), "{dict}");
            let samples = flate_decode(&data, &CAP, None).expect("it inflates");
            let direct = jpeg_decode(file, 1 << 20).expect("it decodes");
            assert_eq!(samples.data, direct.data);
            assert!(!direct.data.is_empty());
        }

        // Lossless, of eight bits, of sixteen and of twelve, the last with each
        // component in a scan of its own; and cut in the first of those.
        for (file, bits) in [
            (
                &include_bytes!("../../../fuzz/corpus/jpeg/lossless-rgb-restarts.jpg")[..],
                8,
            ),
            (
                include_bytes!("../../../fuzz/corpus/jpeg/lossless-grey16.jpg"),
                16,
            ),
            (
                include_bytes!("../../../fuzz/corpus/jpeg/lossless-scans-apart.jpg"),
                12,
            ),
        ] {
            let jpeg = jpeg_image(file, &CAP).expect("it reads");
            assert_eq!(jpeg.route(), JpegRoute::Decoded);
            assert!(jpeg.complete(), "{bits}");
            let direct = jpeg_decode_wide(file, 1 << 20, JpegTransform::Unstated);
            let direct = direct.expect("it decodes");
            assert_eq!(direct.precision, bits);
            let (_, data) = held(&jpeg);
            let samples = flate_decode(&data, &CAP, None).expect("it inflates");
            let read: Vec<u16> = match bits {
                8 => samples.data.iter().map(|byte| u16::from(*byte)).collect(),
                _ => {
                    let pairs = samples.data.chunks(2);
                    let read = pairs.map(|pair| u16::from_be_bytes([pair[0], pair[1]]));
                    read.map(|sample| sample >> (16 - bits)).collect()
                }
            };
            assert_eq!(read, direct.samples, "{bits}");

            let scan = file.windows(2).position(|marker| marker == [0xFF, 0xDA]);
            let cut = &file[..scan.expect("a scan") + 20];
            assert!(!jpeg_image(cut, &CAP).expect("a header").complete());
            // The one scan that has every component is all there is of a file.
            let unended = jpeg_image(&file[..file.len() - 2], &CAP).expect("a header");
            assert_eq!(unended.complete(), bits != 12, "{bits}");
        }

        for (components, adobe, space) in [
            (1, false, "/DeviceGray"),
            (3, true, "/DeviceRGB"),
            (4, false, "/DeviceCMYK"),
            (4, true, "/DeviceCMYK"),
        ] {
            let file = of_twelve_bits(components, adobe);
            let direct = jpeg_decode_wide(&file, 1 << 20, JpegTransform::Unstated);
            let direct = direct.expect("it decodes");
            let level = direct.samples[0];
            assert!(level.abs_diff(3000) <= 1, "{level}");
            assert!(direct.samples.iter().all(|held| *held == level));
            // Ink is what `/DeviceCMYK` holds, and its complement what Adobe's
            // files do.
            let sample = if adobe && components == 4 {
                4095 - level
            } else {
                level
            };
            let jpeg = jpeg_image(&file, &CAP).expect("it reads");
            assert_eq!(jpeg.route(), JpegRoute::Decoded, "{space}");
            assert!(jpeg.complete());
            let (dict, data) = held(&jpeg);
            assert!(dict.contains(space), "{dict}");
            assert!(dict.contains("/BitsPerComponent 16"), "{dict}");
            let samples = flate_decode(&data, &CAP, None).expect("it inflates");
            assert_eq!(samples.data.len(), 8 * 8 * 2 * usize::from(components));
            for held in samples.data.chunks(2) {
                let held = u16::from_be_bytes([held[0], held[1]]);
                // The sample is its high bits, and scaled to 16 it is this too.
                assert_eq!(held >> 4, sample, "{space}, {adobe}");
                let scaled = f64::from(sample) * 65535.0 / 4095.0;
                assert!((f64::from(held) - scaled).abs() <= 0.5 + 1e-9);
            }
            let short = Limits::new(8 * 8 * usize::from(components) - 1);
            assert_eq!(
                jpeg_image(&file, &short).err(),
                Some(JpegError::ExceedsOutputLimit)
            );
        }
    }

    /// A lossless process other than SOF3's, a scan of that which names no
    /// predictor, a hierarchical one, one of two components, and what is no JPEG
    /// or has no picture are refused by name.
    #[test]
    fn a_jpeg_no_document_holds_is_refused_by_name() {
        let file = coded(JpegSourceColour::Gray, JpegProcess::Baseline);
        let frame = file.windows(2).position(|marker| marker == [0xFF, 0xC0]);
        let frame = frame.expect("a baseline frame");
        let of = |marker: u8| {
            let mut other = file.clone();
            other[frame + 1] = marker;
            jpeg_image(&other, &CAP).err()
        };
        assert_eq!(of(0xCB), Some(JpegError::Lossless));
        assert_eq!(of(0xC3), Some(JpegError::Lossless));
        assert_eq!(of(0xC5), Some(JpegError::Differential));
        assert_eq!(
            jpeg_image(&of_twelve_bits(2, false), &CAP).err(),
            Some(JpegError::UnsupportedComponents)
        );
        assert_eq!(jpeg_image(b"BM", &CAP).err(), Some(JpegError::NotJpeg));
        assert_eq!(
            jpeg_image(&file[..frame], &CAP).err(),
            Some(JpegError::Truncated)
        );
    }
}
