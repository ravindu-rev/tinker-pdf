//! An image as the profile of a document has it.
//!
//! Feature documentation: `docs/features/pdfa.md`.
//!
//! ISO 19005 asks more of an image than ISO 32000 does: of the filter its bytes
//! are behind, of how deep its samples are, and of the device they are for. What
//! can be written otherwise with every sample the same is; what cannot is
//! refused.
//!
//! | An image | Under a profile |
//! | --- | --- |
//! | Behind `/LZWDecode`, or with a soft mask that is | The same rows behind `/FlateDecode` and the predictor they had: every part forbids LZW (6.1.10) |
//! | Behind `/JPXDecode`, under part 1 | Its samples: that part is of PDF 1.4, which has no such filter |
//! | Behind `/JPXDecode`, under parts 2 to 4, and not a JP2 file that says its colour once and one depth for all its components | Its samples (ISO 19005-2 6.2.8.3) |
//! | Behind `/JPXDecode`, of samples that are written so and that its file says are of no device: luminance and colour differences, say | Refused: no image dictionary says that of samples |
//! | Behind `/JPXDecode`, of another number of colours than one, three or four | Refused (ISO 19005-2 6.2.8.3) |
//! | Behind `/JPXDecode`, its colours stated in no space that a reader of the filter has to know, CIEJab for one | Refused (ISO 32000-1 7.4.9) |
//! | Of sixteen bits a sample, under part 1 | Refused: that part has eight at the most (6.2.4) |
//! | With a soft mask, under part 1 | Refused: that part has no transparency (6.4) |
//! | In a device colour that is not the destination profile's | Refused (6.2.3.3) |

use std::borrow::Cow;

use tinker_pdf_filters::{
    jpx_decode, jpx_header, lzw_to_zlib, zlib_compress, JpxColour, JpxHeader, Limits,
};

use super::{
    jpeg_shape, ArchivalPart, ArchivalProfile, ArchivalRefusal, CompressedImage, DeviceSpace,
    DocumentBuilder, ImageColorSpace, ImageData, ImageFilter, SoftMask,
};
use crate::jpx_embed::states_a_known_colour;
use crate::limits::MAX_DECODED_STREAM;

impl ArchivalProfile {
    /// Why a document under this profile does not have a JPEG 2000 image as its file, `data`:
    /// what [`super::DocumentBuilder::add_image`] refuses it for, or, as
    /// [`ArchivalRefusal::ImageColour`], that the builder writes its samples in its place. `None`
    /// where the document has it so, and of data that is no such file.
    ///
    /// Plumbing, for a save of a document that is there already.
    #[doc(hidden)]
    #[must_use]
    pub fn refusal_of_jpeg2000(&self, data: &[u8]) -> Option<ArchivalRefusal> {
        let header = jpx_header(data, &Limits::new(MAX_DECODED_STREAM)).ok()?;
        let is_first = self.part == ArchivalPart::One;
        if is_first && header.precision > 8 {
            let bits = header.precision;
            return Some(ArchivalRefusal::SampleDepth { bits });
        }
        let is_taken = !is_first
            && matches!(header.components, 1 | 3 | 4)
            && header.plain
            && header.said_once
            && states_a_known_colour(data);
        (!is_taken).then_some(ArchivalRefusal::ImageColour)
    }
}

/// Hands `write` the image that a document under `profile` has for `image`, and
/// answers what it makes of it: `None` where what `image` holds is no image.
///
/// # Errors
///
/// What of the image the profile does not admit, however it is written.
pub(super) fn admitted<T>(
    profile: &ArchivalProfile,
    image: &ImageData<'_>,
    write: impl FnOnce(&ImageData<'_>) -> Option<T>,
) -> Result<Option<T>, ArchivalRefusal> {
    let admits = |space: Option<DeviceSpace>| match space {
        Some(space) if !DocumentBuilder::admits_device_space(Some(profile), space) => {
            Err(ArchivalRefusal::DeviceColour { space })
        }
        _ => Ok(()),
    };
    let mut held = match image {
        ImageData::Compressed(held) => *held,
        ImageData::Gray8 { .. } | ImageData::Jbig2(_) => return Ok(write(image)),
        ImageData::Rgb8 { .. } => {
            admits(Some(DeviceSpace::Rgb))?;
            return Ok(write(image));
        }
        ImageData::Jpeg(bytes) => {
            admits(jpeg_shape(bytes).map(|(_, _, components)| device_of(components)))?;
            return Ok(write(image));
        }
    };

    if !held.holds_together() {
        return Ok(None);
    }
    let first = profile.part == ArchivalPart::One;
    if first && held.soft_mask.is_some() {
        return Err(ArchivalRefusal::Transparency { feature: "SMask" });
    }
    let samples;
    let mut placed = None;
    if held.filter == Some(ImageFilter::Jpx) {
        let limits = Limits::new(raster(held.width, 5, 16, held.height).max(MAX_DECODED_STREAM));
        let Ok(header) = jpx_header(held.data, &limits) else {
            return Ok(None);
        };
        if !matches!(header.components, 1 | 3 | 4) {
            return Err(ArchivalRefusal::ImageColour);
        }
        if first || !(header.plain && header.said_once) {
            if first && header.precision > 8 {
                let bits = header.precision;
                return Err(ArchivalRefusal::SampleDepth { bits });
            }
            let color_space = sampled_space(&header).ok_or(ArchivalRefusal::ImageColour)?;
            admits(device_space(color_space))?;
            let Ok(read) = jpx_decode(held.data, &limits, &mut Vec::new()) else {
                return Ok(None);
            };
            samples = zlib_compress(&read.samples);
            held = CompressedImage {
                width: read.width,
                height: read.height,
                bits_per_component: read.precision,
                color_space,
                filter: Some(ImageFilter::Flate),
                data: &samples,
                ..held
            };
        } else if states_a_known_colour(held.data) {
            placed = Some(header.colour);
        } else {
            return Err(ArchivalRefusal::ImageColour);
        }
    }
    if first && held.bits_per_component > 8 {
        let bits = held.bits_per_component;
        return Err(ArchivalRefusal::SampleDepth { bits });
    }
    admits(match placed {
        // Of the colours a JP2 file states, this is the one of a device (I.5.3.3).
        Some(JpxColour::Cmyk) => Some(DeviceSpace::Cmyk),
        Some(_) => None,
        None => device_space(held.color_space),
    })?;

    let size = raster(
        held.width,
        held.color_space.components(),
        held.bits_per_component,
        held.height,
    );
    let (filter, data) = without_lzw(held.filter, held.data, size);
    let mask = held.soft_mask.map(|mask| {
        let size = raster(mask.width, 1, mask.bits_per_component, mask.height);
        (mask, without_lzw(mask.filter, mask.data, size))
    });
    let soft_mask = mask.as_ref().map(|(mask, (filter, data))| SoftMask {
        filter: *filter,
        data,
        ..*mask
    });
    Ok(write(&ImageData::Compressed(CompressedImage {
        filter,
        data: &data,
        soft_mask,
        ..held
    })))
}

/// `data` behind a filter every part has: the rows that `/LZWDecode` makes of it,
/// `size` bytes of them, deflated, and any other as it is. A predictor undoes what
/// was done to the rows before they were coded, whichever filter coded them
/// (7.4.4.4).
fn without_lzw(
    filter: Option<ImageFilter>,
    data: &[u8],
    size: usize,
) -> (Option<ImageFilter>, Cow<'_, [u8]>) {
    let deflated = match filter {
        Some(ImageFilter::Lzw) => ImageFilter::Flate,
        Some(ImageFilter::LzwTiffPredictor {
            colors,
            bits_per_component,
            columns,
        }) => ImageFilter::FlateTiffPredictor {
            colors,
            bits_per_component,
            columns,
        },
        other => return (other, Cow::Borrowed(data)),
    };
    let rows = lzw_to_zlib(data, &Limits::new(size), true);
    (Some(deflated), Cow::Owned(rows))
}

/// The bytes that the samples of an image are, each of its rows from a whole byte
/// on (8.9.5.2).
fn raster(width: u32, components: u32, bits: u8, height: u32) -> usize {
    let row = u64::from(width)
        .saturating_mul(u64::from(components))
        .saturating_mul(u64::from(bits))
        .div_ceil(8);
    usize::try_from(row.saturating_mul(u64::from(height))).unwrap_or(usize::MAX)
}

/// The device colour space of so many components, as an image that states no space
/// of its own is written in.
const fn device_of(components: u8) -> DeviceSpace {
    match components {
        1 => DeviceSpace::Gray,
        4 => DeviceSpace::Cmyk,
        _ => DeviceSpace::Rgb,
    }
}

/// The space that the samples of a JPEG 2000 image are written in: the device's of
/// so many components, where its file says that they are of that device or does not
/// say.
fn sampled_space(header: &JpxHeader) -> Option<ImageColorSpace<'static>> {
    let (space, stated) = match header.components {
        1 => (ImageColorSpace::DeviceGray, JpxColour::Greyscale),
        3 => (ImageColorSpace::DeviceRgb, JpxColour::Srgb),
        4 => (ImageColorSpace::DeviceCmyk, JpxColour::Cmyk),
        _ => return None,
    };
    let unsaid = [JpxColour::Unstated, JpxColour::IccProfile];
    (header.colour == stated || unsaid.contains(&header.colour)).then_some(space)
}

/// The device whose colours an image's samples are, where they are a device's
/// (6.2.3.3).
///
/// The samples of an `/Indexed` image are of its table, whose entries are colours
/// of the base space (8.6.6.3).
const fn device_space(space: ImageColorSpace<'_>) -> Option<DeviceSpace> {
    match space {
        ImageColorSpace::DeviceGray => Some(DeviceSpace::Gray),
        ImageColorSpace::DeviceRgb => Some(DeviceSpace::Rgb),
        ImageColorSpace::DeviceCmyk => Some(DeviceSpace::Cmyk),
        ImageColorSpace::Indexed { base, .. } => Some(base),
        // An `/ICCBased` space says itself which device its values are for, and a
        // CIE-based one is of no device. The alternate of a tint space was judged
        // when the space was registered, which is where its device is named.
        ImageColorSpace::Icc { .. }
        | ImageColorSpace::Tint { .. }
        | ImageColorSpace::Cie { .. }
        | ImageColorSpace::Lab => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::ArchivalLevel;
    use tinker_pdf_filters::{flate_decode, jpeg_encode, jpx_encode};
    use tinker_pdf_filters::{JpegOptions, JpegSource, JpegSourceColour};
    use tinker_pdf_filters::{JpxContainer, JpxOptions, JpxSource, PredictorParams};

    const PARTS: [ArchivalPart; 4] = [
        ArchivalPart::One,
        ArchivalPart::Two,
        ArchivalPart::Three,
        ArchivalPart::Four,
    ];

    fn profile(part: ArchivalPart, destination_space: DeviceSpace) -> ArchivalProfile {
        ArchivalProfile {
            part,
            level: (part != ArchivalPart::Four).then_some(ArchivalLevel::B),
            destination_profile: vec![0],
            destination_space,
            output_condition: "a device".to_owned(),
            language: None,
        }
    }

    /// An image as a document has it.
    #[derive(Debug, PartialEq)]
    struct Held {
        filter: Option<ImageFilter>,
        bits: u8,
        space: String,
        data: Vec<u8>,
        mask: Option<(Option<ImageFilter>, Vec<u8>)>,
    }

    fn held(part: ArchivalPart, image: &ImageData<'_>) -> Result<Option<Held>, ArchivalRefusal> {
        let profile = profile(part, DeviceSpace::Rgb);
        admitted(&profile, image, |image| {
            let ImageData::Compressed(image) = image else {
                panic!("a coded image stays one");
            };
            assert!(image.holds_together());
            Some(Held {
                filter: image.filter,
                bits: image.bits_per_component,
                space: format!("{:?}", image.color_space),
                data: image.data.to_vec(),
                mask: image
                    .soft_mask
                    .map(|mask| (mask.filter, mask.data.to_vec())),
            })
        })
    }

    /// `bytes` behind `/LZWDecode`, each of them a code of its own and the table
    /// cleared before a code is of more than nine bits (7.4.4.2).
    fn lzw(bytes: &[u8]) -> Vec<u8> {
        let mut codes = Vec::new();
        for run in bytes.chunks(200) {
            codes.push(256);
            codes.extend(run.iter().map(|&byte| u32::from(byte)));
        }
        codes.push(257);
        let mut bits: Vec<bool> = Vec::new();
        for code in codes {
            bits.extend((0..9).rev().map(|bit| (code >> bit) & 1 == 1));
        }
        let byte = |bits: &[bool]| {
            let set = |(at, &bit): (usize, &bool)| u8::from(bit) << (7 - at);
            bits.iter().enumerate().map(set).sum::<u8>()
        };
        bits.chunks(8).map(byte).collect()
    }

    fn inflated(data: &[u8], predictor: Option<&PredictorParams>) -> Vec<u8> {
        let read = flate_decode(data, &Limits::new(1 << 20), predictor).expect("it reads");
        assert!(read.complete && read.warnings.is_empty());
        read.data
    }

    /// Fifteen by eleven pixels of three bytes, no two alike.
    fn pixels() -> Vec<u8> {
        (0..15 * 11 * 3u32)
            .map(|at| (at * 5 + at / 45) as u8)
            .collect()
    }

    /// **No part has LZW, and an image behind it is the same image behind Flate**:
    /// its rows as they were coded, with the predictor that undoes them, and its
    /// soft mask the same.
    #[test]
    fn an_image_behind_lzw_goes_in_behind_flate() {
        let samples = pixels();
        // Each byte less the one three before it (7.4.4.4's predictor 2).
        let row = |row: &[u8]| {
            let before = |at: usize| at.checked_sub(3).map_or(0, |at| row[at]);
            let less = |(at, byte): (usize, &u8)| byte.wrapping_sub(before(at));
            row.iter().enumerate().map(less).collect::<Vec<u8>>()
        };
        let less: Vec<u8> = samples.chunks(45).flat_map(row).collect();
        let opacity: Vec<u8> = (0..15 * 11).collect();
        let params = PredictorParams {
            predictor: 2,
            colors: 3,
            bits_per_component: 8,
            columns: 15,
        };
        let predicted = ImageFilter::LzwTiffPredictor {
            colors: 3,
            bits_per_component: 8,
            columns: 15,
        };
        for part in PARTS {
            for (filter, rows) in [(ImageFilter::Lzw, &samples), (predicted, &less)] {
                let coded = lzw(rows);
                let mask = lzw(&opacity);
                let masked = part != ArchivalPart::One;
                let image = held(
                    part,
                    &ImageData::Compressed(CompressedImage {
                        width: 15,
                        height: 11,
                        bits_per_component: 8,
                        color_space: ImageColorSpace::DeviceRgb,
                        filter: Some(filter),
                        data: &coded,
                        color_key_mask: None,
                        soft_mask: masked.then_some(SoftMask {
                            width: 15,
                            height: 11,
                            bits_per_component: 8,
                            filter: Some(ImageFilter::Lzw),
                            data: &mask,
                        }),
                    }),
                );
                let image = image.expect("it is admitted").expect("an image");
                assert_eq!((image.bits, image.space.as_str()), (8, "DeviceRgb"));
                match image.filter {
                    Some(ImageFilter::Flate) => assert_eq!(filter, ImageFilter::Lzw),
                    Some(ImageFilter::FlateTiffPredictor {
                        colors: 3,
                        bits_per_component: 8,
                        columns: 15,
                    }) => assert_eq!(filter, predicted),
                    other => panic!("{part:?}: behind {other:?}"),
                }
                assert_eq!(&inflated(&image.data, None), rows);
                let undone = (filter == predicted).then_some(&params);
                assert_eq!(inflated(&image.data, undone), samples);
                let mask = image.mask.map(|(filter, data)| {
                    assert_eq!(filter, Some(ImageFilter::Flate));
                    inflated(&data, None)
                });
                assert_eq!(mask, masked.then(|| opacity.clone()));
            }
        }
    }

    /// The codestream of fifteen by eleven pixels.
    fn codestream(components: u8, precision: u8) -> Vec<u8> {
        let sample = usize::from(precision.div_ceil(8));
        let stride = 15 * usize::from(components) * sample;
        let mut data: Vec<u8> = pixels().into_iter().cycle().take(stride * 11).collect();
        if precision == 12 {
            // Big-endian, and of twelve bits.
            data.iter_mut().step_by(2).for_each(|high| *high &= 0x0F);
        }
        let source = JpxSource {
            width: 15,
            height: 11,
            components: u16::from(components),
            precision,
            signed: false,
            colour: JpxColour::Unstated,
            stride,
            data: &data,
        };
        let options = JpxOptions {
            container: JpxContainer::Codestream,
            ..JpxOptions::default()
        };
        jpx_encode(&source, &options).expect("it encodes")
    }

    /// A JP2 file (T.800 Annex I) of a codestream, whose header says it is of the
    /// enumerated colour space `space` and has `more` in it.
    fn file(components: u8, precision: u8, space: u8, more: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
        let boxed = |name: &[u8; 4], body: &[u8]| {
            let length = u32::try_from(body.len() + 8).expect("a small box");
            [&length.to_be_bytes()[..], name, body].concat()
        };
        // Eleven high, fifteen wide.
        let size = [0, 0, 0, 11, 0, 0, 0, 15, 0, components];
        let size = [&size[..], &[precision - 1, 7, 0, 0]].concat();
        let mut header = boxed(b"ihdr", &size);
        header.extend(boxed(b"colr", &[1, 0, 0, 0, 0, 0, space]));
        for (name, body) in more {
            header.extend(boxed(name, body));
        }
        [
            boxed(b"jP  ", &[0x0D, 0x0A, 0x87, 0x0A]),
            boxed(b"ftyp", b"jp2 \0\0\0\0jp2 "),
            boxed(b"jp2h", &header),
            boxed(b"jp2c", &codestream(components, precision)),
        ]
        .concat()
    }

    fn placed(data: &[u8]) -> ImageData<'_> {
        ImageData::Compressed(CompressedImage {
            width: 15,
            height: 11,
            bits_per_component: 8,
            color_space: ImageColorSpace::DeviceRgb,
            filter: Some(ImageFilter::Jpx),
            data,
            color_key_mask: None,
            soft_mask: None,
        })
    }

    /// **A JPEG 2000 image goes in where the part has the filter and the file says
    /// what the part asks**, byte for byte; and by its samples under part 1, and
    /// under the others from a bare codestream, from a file with two colour
    /// specifications to choose from and from one that states a depth for each
    /// component.
    #[test]
    fn a_jpeg_2000_image_is_its_file_or_its_samples() {
        let images = [
            file(3, 8, 16, &[]),
            // sRGB again, as another specification (I.5.3.3), and a depth for
            // each component (I.5.3.2).
            file(3, 8, 16, &[(b"colr", &[1, 0, 0, 0, 0, 0, 16])]),
            file(3, 8, 16, &[(b"bpcc", &[7, 7, 7])]),
            codestream(3, 8),
        ];
        for part in PARTS {
            for (which, data) in images.iter().enumerate() {
                let image = held(part, &placed(data));
                let image = image.expect("it is admitted").expect("an image");
                assert_eq!((image.bits, image.space.as_str()), (8, "DeviceRgb"));
                if part != ArchivalPart::One && which == 0 {
                    assert_eq!(image.filter, Some(ImageFilter::Jpx));
                    assert_eq!(&image.data, data);
                } else {
                    assert_eq!(image.filter, Some(ImageFilter::Flate), "{part:?} {which}");
                    assert_eq!(inflated(&image.data, None), pixels(), "{part:?} {which}");
                }
            }
            assert_eq!(held(part, &placed(b"no image")), Ok(None));
            // Nor is one with a colour key over samples whose depth its dictionary
            // does not say, whatever becomes of them.
            let ImageData::Compressed(keyed) = placed(&images[0]) else {
                panic!("it is coded");
            };
            let color_key_mask = Some([(0, 0); 3].as_slice());
            let keyed = CompressedImage {
                color_key_mask,
                ..keyed
            };
            assert_eq!(held(part, &ImageData::Compressed(keyed)), Ok(None));
        }
    }

    /// **A JPEG 2000 file is what says that its samples are luminance and colour
    /// differences** (I.5.3.3's 18, sYCC, and T.801's 24), so such an image goes in
    /// as the file it is or not at all: written as samples it would be drawn in the
    /// device's own colours.
    #[test]
    fn luminance_is_not_written_as_a_device_colour() {
        let refused = Err(ArchivalRefusal::ImageColour);
        for space in [18, 24] {
            let once = file(3, 8, space, &[]);
            let twice = file(3, 8, space, &[(b"colr", &[1, 0, 0, 0, 0, 0, space])]);
            for part in PARTS {
                let filter = |data: &[u8]| {
                    let image = held(part, &placed(data));
                    image.map(|image| image.expect("an image").filter)
                };
                let whole = match part {
                    ArchivalPart::One => refused.clone(),
                    _ => Ok(Some(ImageFilter::Jpx)),
                };
                assert_eq!(filter(&once), whole, "{part:?} {space}");
                assert_eq!(filter(&twice), refused, "{part:?} {space}");
            }
        }
        for part in PARTS {
            let two = codestream(2, 8);
            assert_eq!(held(part, &placed(&two)), Err(ArchivalRefusal::ImageColour));
        }
    }

    /// **A colour that a reader of the filter need not know does not go in**
    /// (ISO 32000-1 7.4.9): T.801's 19, CIEJab, and a number that no table has. The
    /// others of its Table M.25 that it has to know do, as the file they are.
    #[test]
    fn a_colour_that_a_reader_need_not_know_is_refused() {
        let refused = Err(ArchivalRefusal::ImageColour);
        for (space, is_known) in [(14, true), (19, false), (20, true), (21, true), (99, false)] {
            let data = file(3, 8, space, &[]);
            for part in PARTS {
                let image = held(part, &placed(&data));
                let filter = image.map(|image| image.expect("an image").filter);
                let wanted = match is_known && part != ArchivalPart::One {
                    true => Ok(Some(ImageFilter::Jpx)),
                    false => refused.clone(),
                };
                assert_eq!(filter, wanted, "{part:?}: EnumCS {space}");
            }
        }
    }

    /// **What no other writing of an image would mend is refused by name**: more
    /// than eight bits a sample and a soft mask under part 1, and under every part
    /// a colour of another device than the one the document is for, which a JPEG's
    /// frame header says of it and a JPEG 2000 file's colour specification.
    #[test]
    fn what_a_part_does_not_admit_is_refused_by_name() {
        let deep = pixels().into_iter().cycle().take(15 * 11 * 6);
        let deep = zlib_compress(&deep.collect::<Vec<u8>>());
        let sixteen = |soft_mask| {
            ImageData::Compressed(CompressedImage {
                width: 15,
                height: 11,
                bits_per_component: 16,
                color_space: ImageColorSpace::DeviceRgb,
                filter: Some(ImageFilter::Flate),
                data: &deep,
                color_key_mask: None,
                soft_mask,
            })
        };
        let mask = SoftMask {
            width: 1,
            height: 1,
            bits_per_component: 8,
            filter: None,
            data: &[127],
        };
        let twelve = file(1, 12, 17, &[]);
        let inks = file(4, 8, 12, &[]);
        let bits = ArchivalRefusal::SampleDepth { bits: 16 };
        let cmyk = ArchivalRefusal::DeviceColour {
            space: DeviceSpace::Cmyk,
        };
        for part in PARTS {
            let first = part == ArchivalPart::One;
            let filter =
                |image: Result<Option<Held>, _>| image.map(|image| image.expect("an image").filter);
            let depth = |filter: ImageFilter| {
                if first {
                    Err(bits.clone())
                } else {
                    Ok(Some(filter))
                }
            };
            assert_eq!(
                filter(held(part, &sixteen(None))),
                depth(ImageFilter::Flate)
            );
            assert_eq!(
                filter(held(part, &placed(&twelve))),
                depth(ImageFilter::Jpx)
            );
            assert_eq!(filter(held(part, &placed(&inks))), Err(cmyk.clone()));
            let transparent = ArchivalRefusal::Transparency { feature: "SMask" };
            assert_eq!(
                held(part, &sixteen(Some(mask))).err(),
                first.then_some(transparent)
            );

            for (destination, refused) in [
                (DeviceSpace::Rgb, None),
                (DeviceSpace::Cmyk, Some(DeviceSpace::Rgb)),
                (DeviceSpace::Gray, Some(DeviceSpace::Rgb)),
            ] {
                let samples = pixels();
                let source = JpegSource {
                    width: 15,
                    height: 11,
                    colour: JpegSourceColour::Rgb,
                    stride: 45,
                    data: &samples,
                };
                let jpeg = jpeg_encode(&source, &JpegOptions::default()).expect("it encodes");
                let profile = profile(part, destination);
                let judged = |image: &ImageData<'_>| admitted(&profile, image, |_| Some(()));
                let refused = refused.map(|space| ArchivalRefusal::DeviceColour { space });
                let raw = ImageData::Rgb8 {
                    width: 15,
                    height: 11,
                    data: &samples,
                };
                assert_eq!(judged(&ImageData::Jpeg(&jpeg)).err(), refused);
                assert_eq!(judged(&raw).err(), refused);
                let grey = ImageData::Gray8 {
                    width: 15,
                    height: 11,
                    data: &samples,
                };
                assert_eq!(judged(&grey), Ok(Some(())));
            }
        }
    }
}
