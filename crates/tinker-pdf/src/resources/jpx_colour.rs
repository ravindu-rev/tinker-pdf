//! What the samples of a JPEG 2000 file are of where its image dictionary names no space
//! (ISO 32000-1, 7.4.9): the first of the file's own colour specifications that this engine
//! draws in, and the device space of as many components where there is none.

use std::borrow::Cow;

use tinker_pdf_color::ColorSpace;
use tinker_pdf_filters::{JpxColourSpec, JpxHeader, JpxImage};

/// The spaces of T.800 Table I.10 and T.801 Table M.25 that are read, by their `EnumCS`.
mod number {
    pub(super) const BI_LEVEL: u32 = 0;
    pub(super) const YCBCR_1: u32 = 1;
    pub(super) const YCBCR_2: u32 = 3;
    pub(super) const YCBCR_3: u32 = 4;
    pub(super) const CMY: u32 = 11;
    pub(super) const CMYK: u32 = 12;
    pub(super) const YCCK: u32 = 13;
    pub(super) const CIELAB: u32 = 14;
    pub(super) const BI_LEVEL_2: u32 = 15;
    pub(super) const SRGB: u32 = 16;
    pub(super) const GREYSCALE: u32 = 17;
    pub(super) const SYCC: u32 = 18;
    pub(super) const YPBPR_1125: u32 = 22;
    pub(super) const YPBPR_1250: u32 = 23;
}

/// The colours that a file says its samples have.
pub(super) struct FileColour {
    /// The space of what [`FileColour::read`] gives.
    pub(super) space: ColorSpace,
    /// What the least and the most of each component stand for in it, where they stand for
    /// another than by themselves (Table 90).
    pub(super) decode: Vec<(f64, f64)>,
    /// What the samples are where they are not its components.
    coding: Option<Coding>,
}

/// How the samples of a file give the components of a space that they are not.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Coding {
    /// They give red, green and blue.
    Luma(Luma),
    /// The first three give the red, green and blue that cyan, magenta and yellow leave of the
    /// light, and the fourth is black.
    LumaOfInks(Luma),
    /// They are cyan, magenta and yellow, and there is no black.
    WithoutBlack,
}

/// How a luminance and two differences of colour, blue's and red's from it, are coded.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Luma {
    /// What red and blue weigh in the luminance; green weighs the rest.
    red: f64,
    blue: f64,
    /// Whether they keep to what video leaves them of the range: of eight bits 16 to 235 for the
    /// luminance, and 16 to 240 for a difference.
    is_narrow: bool,
}

/// BT.601-5, 3.5.1: what sYCC, T.801's three YCbCr spaces and its YPbPr of 1250 lines go by
/// (BT.709-3, 4.2).
const BT601: Luma = Luma {
    red: 0.299,
    blue: 0.114,
    is_narrow: false,
};

/// BT.709-3, 4.2, of 1125 lines.
const BT709: Luma = Luma {
    red: 0.2126,
    blue: 0.0722,
    is_narrow: false,
};

/// How many values a sample of `depth` bits has.
fn values(depth: u8) -> f64 {
    f64::from(1u32 << depth.clamp(1, 16))
}

impl Luma {
    fn narrow(self) -> Luma {
        Luma {
            is_narrow: true,
            ..self
        }
    }

    /// Red, green and blue, each from 0 to 1 where there is such a colour, of the three samples
    /// `coded` of `depth` bits.
    fn light(self, coded: [f64; 3], depth: u8) -> [f64; 3] {
        let [luma, blue, red] = match self.is_narrow {
            true => {
                let [luma, blue, red] = coded.map(|sample| sample * 256.0 / values(depth));
                let difference = |sample: f64| (sample - 128.0) / 224.0;
                [(luma - 16.0) / 219.0, difference(blue), difference(red)]
            }
            false => {
                let (most, middle) = (values(depth) - 1.0, values(depth) / 2.0);
                let [luma, blue, red] = coded;
                [luma / most, (blue - middle) / most, (red - middle) / most]
            }
        };
        let red = luma + 2.0 * (1.0 - self.red) * red;
        let blue = luma + 2.0 * (1.0 - self.blue) * blue;
        let green = (luma - self.red * red - self.blue * blue) / (1.0 - self.red - self.blue);
        [red, green, blue]
    }
}

impl FileColour {
    /// The first of `specs`, what the file of `header` states of its colours, that is drawn in,
    /// where `profile` makes a space of an ICC profile.
    pub(super) fn stated(
        specs: &[JpxColourSpec<'_>],
        header: &JpxHeader,
        profile: impl Fn(&[u8]) -> Option<ColorSpace>,
    ) -> Option<FileColour> {
        let mut read = specs.iter().filter_map(|spec| match *spec {
            JpxColourSpec::Profile(bytes) => {
                let space = profile(bytes)?;
                let is_of_these = space.components() == usize::from(header.components);
                is_of_these.then(|| FileColour::plain(space))
            }
            JpxColourSpec::Enumerated { space, parameters } => {
                FileColour::enumerated(space, parameters, header)
            }
        });
        read.next()
    }

    /// The device space of as many `components`, where there is one.
    pub(super) fn of_count(components: u8) -> Option<FileColour> {
        super::device_space(components).map(FileColour::plain)
    }

    fn plain(space: ColorSpace) -> FileColour {
        FileColour {
            space,
            decode: Vec::new(),
            coding: None,
        }
    }

    fn enumerated(space: u32, parameters: &[u8], header: &JpxHeader) -> Option<FileColour> {
        let of = |space, coding| FileColour {
            coding: Some(coding),
            ..FileColour::plain(space)
        };
        let (gray, rgb, cmyk) = (
            ColorSpace::DeviceGray,
            ColorSpace::DeviceRgb,
            ColorSpace::DeviceCmyk,
        );
        let (components, colour) = match space {
            // 0 is white.
            number::BI_LEVEL => {
                let colour = FileColour {
                    decode: vec![(1.0, 0.0)],
                    ..FileColour::plain(gray)
                };
                (1, colour)
            }
            number::BI_LEVEL_2 | number::GREYSCALE => (1, FileColour::plain(gray)),
            number::SRGB => (3, FileColour::plain(rgb)),
            number::SYCC | number::YCBCR_2 => (3, of(rgb, Coding::Luma(BT601))),
            number::YCBCR_1 | number::YCBCR_3 | number::YPBPR_1250 => {
                (3, of(rgb, Coding::Luma(BT601.narrow())))
            }
            number::YPBPR_1125 => (3, of(rgb, Coding::Luma(BT709.narrow()))),
            number::CMY => (3, of(cmyk, Coding::WithoutBlack)),
            number::CMYK => (4, FileColour::plain(cmyk)),
            number::YCCK => (4, of(cmyk, Coding::LumaOfInks(BT601))),
            // Signed samples are of another range.
            number::CIELAB if !header.signed => (3, FileColour::lab(parameters, header.depth)?),
            _ => return None,
        };
        (components == header.components).then_some(colour)
    }

    /// T.801 M.11.7.4.1: CIELab, whose `parameters` are for each component the range of its
    /// values and what is added to one of them, and then the illuminant; and what they are where
    /// a file leaves them out, for unsigned samples of `depth` bits.
    fn lab(parameters: &[u8], depth: u8) -> Option<FileColour> {
        let middle = values(depth) / 2.0;
        let mut stated = [100.0, 0.0, 170.0, middle, 200.0, middle * 0.75];
        if !parameters.is_empty() {
            for (at, number) in stated.iter_mut().enumerate() {
                let bytes = parameters.get(at * 4..at * 4 + 4)?.try_into().ok()?;
                *number = f64::from(u32::from_be_bytes(bytes));
            }
        }
        // Equation M-18, solved for the value.
        let most = values(depth) - 1.0;
        let ends = |range: f64, offset: f64| {
            let value = |sample: f64| (sample - offset) * range / most;
            (value(0.0), value(most))
        };
        let [light, light_offset, a, a_offset, b, b_offset] = stated;
        let (a, b) = (ends(a, a_offset), ends(b, b_offset));
        Some(FileColour {
            space: ColorSpace::Lab {
                range: [a.0, a.1, b.0, b.1],
            },
            decode: vec![ends(light, light_offset), a, b],
            coding: None,
        })
    }

    /// The colours of a space that is named beside the file, which its own give way to.
    pub(super) fn named(space: ColorSpace) -> FileColour {
        FileColour::plain(space)
    }

    /// Whether the space is a device's.
    pub(super) fn is_of_a_device(&self) -> bool {
        matches!(
            self.space,
            ColorSpace::DeviceGray | ColorSpace::DeviceRgb | ColorSpace::DeviceCmyk
        )
    }

    /// Whether the samples are the components of the space as they are.
    pub(super) fn is_plain(&self) -> bool {
        self.coding.is_none() && self.decode.is_empty()
    }

    /// The components that the samples of `image` give, laid out as those are: a pixel's
    /// together, each of eight bits or of sixteen.
    pub(super) fn read<'a>(&self, image: &'a JpxImage) -> Cow<'a, [u8]> {
        let Some(coding) = self.coding else {
            return Cow::Borrowed(&image.samples);
        };
        let size = usize::from(image.precision > 8) + 1;
        // The most of what a sample is held in, and of what it was coded in.
        let held = values(image.precision) - 1.0;
        let coded = values(image.depth) - 1.0;
        let pixels = usize::from(image.components).max(1) * size;
        let pixels = image.samples.chunks_exact(pixels);
        let components = self.space.components();
        let mut read = Vec::with_capacity(pixels.len() * components * size);
        for pixel in pixels {
            let sample = |at: usize| {
                let bytes = pixel.get(at * size..(at + 1) * size).unwrap_or_default();
                let value = bytes
                    .iter()
                    .fold(0, |value, byte| (value << 8) | u32::from(*byte));
                (f64::from(value) * coded / held).round()
            };
            let light = |luma: Luma| luma.light([0, 1, 2].map(sample), image.depth);
            let given = match coding {
                Coding::Luma(luma) => {
                    let [red, green, blue] = light(luma);
                    [red, green, blue, 0.0]
                }
                Coding::LumaOfInks(luma) => {
                    let [red, green, blue] = light(luma);
                    [1.0 - red, 1.0 - green, 1.0 - blue, sample(3) / coded]
                }
                Coding::WithoutBlack => {
                    let [cyan, magenta, yellow] = [0, 1, 2].map(sample);
                    [cyan / coded, magenta / coded, yellow / coded, 0.0]
                }
            };
            for component in given.iter().take(components) {
                let value = (component.clamp(0.0, 1.0) * held).round() as u16;
                read.extend_from_slice(&value.to_be_bytes()[2 - size..]);
            }
        }
        Cow::Owned(read)
    }
}
