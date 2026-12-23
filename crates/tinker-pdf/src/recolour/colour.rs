//! What a colour is in another device space: the arithmetic of the device
//! relations (8.6.4), in which this engine draws them.

use tinker_pdf_color::{icc, ColorSpace};
use tinker_pdf_content::Rgb16;

/// A device colour space (8.6.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DeviceSpace {
    /// DeviceGray, black to white in one component.
    Gray,
    /// DeviceRGB, the light of three primaries.
    Rgb,
    /// DeviceCMYK, how much of four inks there is.
    Cmyk,
}

impl DeviceSpace {
    pub(super) const ALL: [DeviceSpace; 3] =
        [DeviceSpace::Gray, DeviceSpace::Rgb, DeviceSpace::Cmyk];

    /// The one a space with as many components is read as (8.6.5.5).
    pub(super) fn of_count(components: usize) -> Option<DeviceSpace> {
        match components {
            1 => Some(DeviceSpace::Gray),
            3 => Some(DeviceSpace::Rgb),
            4 => Some(DeviceSpace::Cmyk),
            _ => None,
        }
    }

    /// The colour that `components` are where no space is named: their number says of
    /// which, and any but one or four is read as red, green and blue.
    pub(super) fn by_count(mut components: Vec<f64>) -> (DeviceSpace, Vec<f64>) {
        let space = match components.len() {
            1 => DeviceSpace::Gray,
            4 => DeviceSpace::Cmyk,
            _ => DeviceSpace::Rgb,
        };
        components.resize(space.components(), 0.0);
        (space, components)
    }

    /// The one whose colours `space` states, a CIE-based space (8.6.5) and an ICC
    /// profile's by what their components are; `None` of one whose components are of
    /// neither.
    pub(super) fn of(space: &ColorSpace) -> Option<DeviceSpace> {
        match space {
            ColorSpace::DeviceGray | ColorSpace::CalGray { .. } => Some(DeviceSpace::Gray),
            ColorSpace::DeviceRgb | ColorSpace::CalRgb { .. } => Some(DeviceSpace::Rgb),
            ColorSpace::DeviceCmyk => Some(DeviceSpace::Cmyk),
            ColorSpace::Approximated { components } => DeviceSpace::of_count(*components),
            ColorSpace::Icc {
                transforms,
                components,
            } => match transforms.source().and_then(icc::data_space) {
                Some(data) => match &data {
                    b"GRAY" => Some(DeviceSpace::Gray),
                    b"RGB " => Some(DeviceSpace::Rgb),
                    b"CMYK" => Some(DeviceSpace::Cmyk),
                    _ => None,
                },
                None => DeviceSpace::of_count(*components),
            },
            ColorSpace::Indexed { base, .. } => DeviceSpace::of(base),
            ColorSpace::Separation { .. } | ColorSpace::Lab { .. } | ColorSpace::Pattern { .. } => {
                None
            }
        }
    }

    /// The one that is `space`, or that it is read as.
    pub(super) fn is(space: &ColorSpace) -> Option<DeviceSpace> {
        match space {
            ColorSpace::DeviceGray => Some(DeviceSpace::Gray),
            ColorSpace::DeviceRgb => Some(DeviceSpace::Rgb),
            ColorSpace::DeviceCmyk => Some(DeviceSpace::Cmyk),
            ColorSpace::Approximated { components } => DeviceSpace::of_count(*components),
            _ => None,
        }
    }

    pub(super) fn space(self) -> ColorSpace {
        match self {
            DeviceSpace::Gray => ColorSpace::DeviceGray,
            DeviceSpace::Rgb => ColorSpace::DeviceRgb,
            DeviceSpace::Cmyk => ColorSpace::DeviceCmyk,
        }
    }

    pub(super) fn components(self) -> usize {
        self.space().components()
    }

    /// Its name, and that of the space a scope has it be (8.6.5.6).
    pub(super) fn name(self) -> &'static [u8] {
        match self {
            DeviceSpace::Gray => b"DeviceGray",
            DeviceSpace::Rgb => b"DeviceRGB",
            DeviceSpace::Cmyk => b"DeviceCMYK",
        }
    }

    pub(super) fn default(self) -> &'static [u8] {
        match self {
            DeviceSpace::Gray => b"DefaultGray",
            DeviceSpace::Rgb => b"DefaultRGB",
            DeviceSpace::Cmyk => b"DefaultCMYK",
        }
    }

    /// The colour of this space that `light` is.
    ///
    /// The fewest decimals are given that are drawn alike: to the bit at sixteen bits
    /// a channel, whatever a colour was drawn in before, but for a grey.
    pub(super) fn colour(self, light: &Light) -> Vec<f64> {
        let [r, g, b] = light.held();
        let drawn = |components: &[f64]| self.space().to_rgb16(components);
        match self {
            DeviceSpace::Gray => {
                let level = f64::from(grey(light.bytes()));
                let exact = 0.3 * r + 0.59 * g + 0.11 * b;
                let grey = held(exact, level);
                let wanted = drawn(&[grey]);
                shortest(&[grey], |grey| drawn(grey) == wanted)
            }
            DeviceSpace::Rgb => {
                let wanted = drawn(&[r, g, b]);
                let channel = |at: usize, value: f64| {
                    let mut shortened = shortest(&[value], |value| {
                        ColorSpace::DeviceGray.to_rgb16(value)[0] == wanted[at]
                    });
                    shortened.pop().unwrap_or(value)
                };
                vec![channel(0, r), channel(1, g), channel(2, b)]
            }
            DeviceSpace::Cmyk => {
                let wanted = ColorSpace::DeviceRgb.to_rgb16(&[r, g, b]);
                shortest(&inks([r, g, b]), |inks| drawn(inks) == wanted)
            }
        }
    }
}

impl DeviceSpace {
    /// The samples that light of `most` a channel is, each of `most` too and the nearest to
    /// what the relations have it be: the first of them, as many as there are components.
    pub(super) fn samples(self, light: [u32; 3], most: u32) -> [u32; 4] {
        let [r, g, b] = light.map(u64::from);
        let samples = match self {
            DeviceSpace::Gray => [(30 * r + 59 * g + 11 * b + 50) / 100, 0, 0, 0],
            DeviceSpace::Rgb => [r, g, b, 0],
            DeviceSpace::Cmyk => {
                let (most, lightest) = (u64::from(most), r.max(g).max(b));
                // There is no ink but black in what is black.
                let ink = |light: u64| {
                    let ink = 2 * most * (lightest - light) + lightest;
                    ink.checked_div(2 * lightest).unwrap_or(0)
                };
                [ink(r), ink(g), ink(b), most.saturating_sub(lightest)]
            }
        };
        samples.map(|sample| u32::try_from(sample).unwrap_or(most))
    }
}

/// Whether the colours of `space` are how much there is of colorants of its own (8.6.6.4,
/// 8.6.6.5), or are chosen among such.
pub(super) fn is_spot(space: &ColorSpace) -> bool {
    match space {
        ColorSpace::Separation { .. } => true,
        ColorSpace::Indexed { base, .. } => is_spot(base),
        _ => false,
    }
}

/// The inks that are `light`: the most black there is in it, and of the others what
/// is left of each.
pub(super) fn inks([r, g, b]: [f64; 3]) -> [f64; 4] {
    let most = r.max(g).max(b);
    let ink = |light: f64| match most > 0.0 {
        true => 1.0 - light / most,
        false => 0.0,
    };
    [ink(r), ink(g), ink(b), 1.0 - most]
}

/// The grey of a colour drawn in these bytes, to the nearest level.
pub(super) fn grey(light: [u8; 3]) -> u8 {
    let [grey, ..] = DeviceSpace::Gray.samples(light.map(u32::from), 255);
    u8::try_from(grey).unwrap_or(u8::MAX)
}

/// `value`, or the nearest to it that is drawn as the byte `level`.
fn held(value: f64, level: f64) -> f64 {
    let most = level + 0.499;
    value.clamp((level - 0.499) / 255.0, most / 255.0)
}

/// `values` with as few decimals as `fits` lets them have.
fn shortest(values: &[f64], fits: impl Fn(&[f64]) -> bool) -> Vec<f64> {
    let mut scale = 1.0;
    for _ in 0..=17 {
        let shortened: Vec<f64> = values.iter().map(|v| (v * scale).round() / scale).collect();
        if fits(&shortened) {
            return shortened;
        }
        scale *= 10.0;
    }
    values.to_vec()
}

/// What a colour is drawn in: red, green and blue.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Light {
    exact: [f64; 3],
    drawn: [u16; 3],
}

impl Light {
    /// That of a colour of `space`.
    pub(super) fn of(space: DeviceSpace, components: &[f64]) -> Light {
        let space = space.space();
        Light {
            exact: space.to_light_in(components, icc::Conversion::default()),
            drawn: space.to_rgb16(components),
        }
    }

    /// That of a colour of which nothing is known but how it is drawn.
    pub(super) fn drawn(drawn: Rgb16) -> Light {
        let drawn = [drawn.r, drawn.g, drawn.b];
        let exact = drawn.map(|channel| f64::from(channel) / 65_535.0);
        Light { exact, drawn }
    }

    pub(super) fn is_drawn(&self, drawn: Rgb16) -> bool {
        self.drawn == [drawn.r, drawn.g, drawn.b]
    }

    /// What it is drawn in at eight bits a channel.
    pub(super) fn bytes(&self) -> [u8; 3] {
        self.drawn.map(|channel| channel.to_be_bytes()[0])
    }

    /// Each channel, to be drawn in the byte it is.
    fn held(&self) -> [f64; 3] {
        let [r, g, b] = self.bytes().map(f64::from);
        let [red, green, blue] = self.exact;
        [held(red, r), held(green, g), held(blue, b)]
    }
}
